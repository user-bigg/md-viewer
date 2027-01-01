use std::{
    cell::RefCell,
    ops::Range,
    path::Path,
    ptr::NonNull,
    time::{Duration, Instant},
};

use block2::RcBlock;
use md_viewer::ui::editor::Editor;

mod common;
use common::{Cases, grows_evenly, wait};
use objc2::{
    AnyThread, MainThreadMarker, MainThreadOnly, msg_send,
    rc::{Retained, autoreleasepool},
    runtime::{AnyObject, Bool, Sel},
    sel,
};
use objc2_app_kit::{
    NSApplication, NSBackingStoreType, NSCursor, NSEvent, NSEventMask, NSEventModifierFlags, NSEventType,
    NSFont, NSFontAttributeName, NSKernAttributeName, NSMenuItem, NSParagraphStyle,
    NSParagraphStyleAttributeName, NSPasteboard, NSPasteboardNameFind, NSPasteboardTypeString, NSScrollView,
    NSScroller, NSStandardKeyBindingResponding, NSTextContainer, NSTextContentManagerEnumerationOptions,
    NSTextElement, NSTextElementProvider, NSTextField, NSTextFinderAction, NSTextInputClient,
    NSTextLayoutManagerSegmentOptions, NSTextLayoutManagerSegmentType, NSTextParagraph, NSTextRange,
    NSTextSelectionDataSource, NSView, NSWindow, NSWindowStyleMask,
};
use objc2_foundation::{
    NSArgumentDomain, NSAttributedString, NSDate, NSDictionary, NSNotFound, NSNotification, NSNumber,
    NSPoint, NSProcessInfo, NSRange, NSRect, NSRunLoop, NSSize, NSString, NSUserDefaults,
};

fn main() {
    let mtm = MainThreadMarker::new().unwrap();
    prefer_substitutions();
    NSApplication::sharedApplication(mtm);
    let (window, editor) = open(mtm, "## Привет\n\nтекст **жирный** 👋\n");
    let mut cases = Cases::new();
    cases.run("first_steps", || check_first_steps(&window, &editor));
    cases.run("caret_height", || check_caret_height(&editor));
    cases.run("first_letter", || check_first_letter(&window, &editor));
    cases.run("films", || check_films(&window, &editor));
    cases.run("image_clicks", || check_image_clicks(&window, &editor));
    cases.run("keys", || check_keys(&window, &editor));
    cases.run("cut_line", || check_cut_line(&window, &editor));
    cases.run("page_stays_still", || check_page_stays_still(&window, &editor));
    cases.run("unusual_text", || check_unusual_text(&window, &editor));
    cases.run("long_code", || check_long_code(&window, &editor));
    cases.run("tables", || check_tables(&window, &editor));
    cases.run("writing_tools", || check_writing_tools(&window, &editor));
    cases.run("shrinking_text", || check_shrinking_text(&window, &editor));
    cases.run("composing_over_text", || check_composing_over_text(mtm));
    cases.run("search_back", || check_search_back(&window, &editor));
    cases.run("undo_while_composing", || {
        check_undo_while_composing(&window, &editor)
    });
    cases.run("still_scroller", || check_still_scroller(&window, &editor));
    cases.run("dragged_scroller", || check_dragged_scroller(&window, &editor));
    cases.run("escaped_pipes", || check_escaped_pipes(&window, &editor));
    cases.run("copy_while_composing", || {
        check_copy_while_composing(&window, &editor)
    });
    cases.run("many_hidden_characters", || {
        check_many_hidden_characters(&window, &editor)
    });
    cases.run("broken_cell_text", || check_broken_cell_text(&window, &editor));
    cases.run("selection", || check_selection(&window, &editor));
    cases.run("clicks", || check_clicks(&window, &editor));
    cases.run("hints", || check_hints(&window, &editor));
    cases.run("wide_table_drags", || check_wide_table_drags(&window, &editor));
    cases.run("below_table", || check_below_table(&window, &editor));
    cases.run("ruler", || check_ruler(&window, &editor));
    cases.run("click_at_the_end", || check_click_at_the_end(&window, &editor));
    cases.run("nested_items", || check_nested_items(&window, &editor));
    cases.run("code_indent", || check_code_indent(&window, &editor));
    cases.run("copied_cells", || check_copied_cells(&window, &editor));
    cases.run("keyboard_selection", || {
        check_keyboard_selection(&window, &editor)
    });
    cases.run("quote_marks", || check_quote_marks(&window, &editor));
    cases.run("quotes_in_items", || check_quotes_in_items(&window, &editor));
    cases.run("quoted_blocks", || check_quoted_blocks(&window, &editor));
    cases.run("margin_clicks", || check_margin_clicks(&window, &editor));
    cases.run("random_edits", || check_random_edits(&window, &editor));
    cases.run("links", || check_links(&window, &editor));
    cases.run("resizing", || check_resizing(&window, &editor));
    cases.run("end_while_resizing", || {
        check_end_while_resizing(&window, &editor)
    });
    cases.run("tables_while_resizing", || {
        check_tables_while_resizing(&window, &editor)
    });
    cases.run("image_while_resizing", || {
        check_image_while_resizing(&window, &editor)
    });
    cases.run("zoom", || check_zoom(&window, &editor));
    cases.run("find", || check_find(mtm, &editor));
    cases.run("shown_range", || check_shown_range(&editor));
    cases.run("system_habits", || check_system_habits(&editor));
    cases.run("text_kit", || {
        assert!(editor.textLayoutManager().is_some(), "fell back to TextKit 1");
    });
    cases.finish("editor");
}

fn prefer_substitutions() {
    let defaults = NSUserDefaults::standardUserDefaults();
    let on = NSNumber::new_bool(true);
    let on: &AnyObject = &on;
    let keys = [
        "NSAutomaticQuoteSubstitutionEnabled",
        "NSAutomaticDashSubstitutionEnabled",
        "NSAutomaticTextReplacementEnabled",
        "NSAutomaticSpellingCorrectionEnabled",
    ]
    .map(NSString::from_str);
    let keys = keys.each_ref().map(|key| &**key);
    let wanted = NSDictionary::from_slices(&keys, &[on; 4]);
    unsafe { defaults.setVolatileDomain_forName(&wanted, NSArgumentDomain) };
}

fn check_first_steps(window: &NSWindow, editor: &Editor) {
    assert!(!editor.isEditable(), "a file opens for reading");
    assert_eq!(editor.selectedRange(), NSRange::new(0, 0));
    window.makeFirstResponder(Some(editor));
    assert_eq!(visible(editor), "# Привет\n\nтекст жирный 👋\n");
    editor.setEditable(true);

    assert_eq!(visible(editor), "# Привет\n\nтекст жирный 👋\n");
    window.makeFirstResponder(Some(editor));
    select(editor, 0);
    assert_eq!(visible(editor), "## Привет\n\nтекст жирный 👋\n");
    select(editor, 20);
    assert_eq!(visible(editor), "# Привет\n\nтекст **жирный** 👋\n");

    let original = editor.string().to_string();
    insert(editor, "очень ");
    assert_eq!(
        editor.string().to_string(),
        original.replace("**жирный", "**жочень ирный")
    );
    editor.undoManager().unwrap().undo();
    assert_eq!(editor.string().to_string(), original);
    assert_eq!(visible(editor), "# Привет\n\nтекст **жирный** 👋\n");

    window.makeFirstResponder(None);
    assert_eq!(visible(editor), "# Привет\n\nтекст жирный 👋\n");

    window.makeFirstResponder(Some(editor));
    select(editor, 20);
    let before = visible(editor);
    editor.setSelectedRange(NSRange::new(0, editor.string().length()));
    assert_eq!(visible(editor), before, "selecting must not reveal markers");

    editor.load("- [ ] дело\n- [x] done", Path::new("docs"));
    assert_eq!(visible(editor), "дело\ndone");
    assert!(editor.toggle_task(0));
    assert!(!editor.isEditable(), "a checkbox click keeps reading mode");
    assert!(editor.toggle_task(11));
    assert_eq!(editor.string().to_string(), "- [x] дело\n- [ ] done");
    editor.undoManager().unwrap().undo();
    assert!(!editor.toggle_task(100));

    editor.load("- [ ] a\n- [ ] b", Path::new("docs"));
    let left = editor.textContainerOrigin().x + 80.0;
    let box_center = NSPoint::new(left - 15.0, 48.0 + 24.0 + 6.0 + 14.0);
    let arrow = NSCursor::arrowCursor();
    NSCursor::IBeamCursor().set();
    editor.mouseMoved(&mouse(window, editor, NSEventType::MouseMoved, box_center, 0));
    assert_eq!(NSCursor::currentCursor(), arrow, "a checkbox shows the arrow");
    editor.mouseMoved(&mouse(
        window,
        editor,
        NSEventType::MouseMoved,
        NSPoint::new(left + 4.0, 92.0),
        0,
    ));
    assert_ne!(NSCursor::currentCursor(), arrow, "text shows the text cursor");
    click(window, editor, box_center, 1);
    assert_eq!(editor.string().to_string(), "- [ ] a\n- [x] b");

    editor.load(include_str!("../docs/example.md"), Path::new("docs"));
    assert_eq!(editor.string().to_string(), include_str!("../docs/example.md"));
}

fn check_caret_height(editor: &Editor) {
    editor.load("one\n\ntwo\n", Path::new("docs"));
    for (row, baseline_row) in [(48.0, 0.0), (72.0, 1.0), (84.0, 2.0)] {
        let tall = NSRect::new(NSPoint::new(130.0, row), NSSize::new(2.0, 12.0));
        let caret = editor.fitted_caret(tall).unwrap();
        assert_eq!(caret.size.height, 19.0, "caret height in row {baseline_row}");
    }
    let caret_in = |source: &str| {
        editor.load(source, Path::new("docs"));
        let line = NSRect::new(NSPoint::new(80.0, 48.0), NSSize::new(2.0, 24.0));
        editor.fitted_caret(line).unwrap()
    };
    assert_eq!(caret_in(""), caret_in("x"), "an empty file has a usual caret");
    for marker in ["- ", "- [ ] ", "1. ", "> - ", "# "] {
        let typed = caret_in(&format!("{marker}x\n{marker}y"));
        let empty = caret_in(&format!("{marker}\n{marker}y"));
        assert_eq!(empty, typed, "an empty {marker:?} has a usual caret");
    }
    for (text, row) in [
        ("one", 84.0),
        ("one\n\n", 96.0),
        ("# one", 96.0),
        ("one\n\ntwo", 84.0),
    ] {
        editor.load(text, Path::new("docs"));
        editor.setEditable(true);
        select(editor, text.find("\n\ntwo").unwrap_or(text.len()));
        let place = || {
            let line = NSRect::new(NSPoint::new(80.0, row), NSSize::new(2.0, 12.0));
            let manager = editor.textLayoutManager().unwrap();
            manager.ensureLayoutForRange(&manager.documentRange());
            editor.fitted_caret(line).unwrap().origin.y
        };
        unsafe { editor.insertNewline(None) };
        let empty = place();
        insert(editor, "x");
        assert_eq!(
            empty,
            place(),
            "a letter moves the caret only sideways after {text:?}"
        );
    }
}

fn check_first_letter(window: &NSWindow, editor: &Editor) {
    let enter = sel!(insertNewline:);
    let shift = sel!(insertLineBreak:);
    let blocks = [
        "abc",
        "# abc",
        "- abc",
        "- [ ] abc",
        "1. abc",
        "> abc",
        "> - abc",
        "> > abc",
        "- > abc",
    ];
    let tails = ["", "\n\nafter", "\n\n- after"];
    let table = "| a | b |\n|---|---|\n| c | d |";
    let mut cases = vec![
        ("> ```\n> abc\n> ```".to_owned(), vec![enter]),
        (table.to_owned(), vec![enter]),
    ];
    for block in ["> abc", "> > abc", "- > abc", "- >> abc"] {
        for tail in ["\n- after", "\n# after"] {
            let source = format!("{block}{tail}");
            cases.extend([enter, shift].map(|key| (source.clone(), vec![key])));
        }
    }
    for block in blocks {
        for tail in tails {
            let source = format!("{block}{tail}");
            cases.extend([vec![enter], vec![enter, enter]].map(|keys| (source.clone(), keys)));
            if !block.contains('#') && !tail.contains('-') {
                cases.push((source, vec![shift]));
            }
        }
    }
    let look = || {
        let manager = editor.textLayoutManager().unwrap();
        let place = NSRect::new(NSPoint::ZERO, NSSize::new(2.0, 24.0));
        draw(window);
        let caret = editor.caret_frame(place);
        manager.ensureLayoutForRange(&manager.documentRange());
        let end = manager.documentRange().endLocation();
        let last = manager.locationFromLocation_withOffset(&end, -1).unwrap();
        let last = manager.textLayoutFragmentForLocation(&last).unwrap();
        let has_tail = editor.source().ends_with("after");
        let bottom = last.layoutFragmentFrame().origin.y + last.layoutFragmentFrame().size.height;
        (caret.origin.y, caret.size.height, has_tail.then_some(bottom))
    };
    for (source, keys) in cases {
        edit(window, editor, &source);
        let end = source
            .find("abc")
            .map_or_else(|| source.rfind(" |").unwrap(), |start| start + 3);
        select(editor, end);
        for key in keys {
            let _: () = unsafe { msg_send![editor, doCommandBySelector: key] };
        }
        let empty = (editor.source(), look());
        insert(editor, "x");
        assert_eq!(
            empty.1,
            look(),
            "the first letter in {:?} moves something",
            empty.0
        );
    }
}

fn check_keys(window: &NSWindow, editor: &Editor) {
    let source = "- [x] Keep\n- [ ] Draw\n- [ ] End\n";
    editor.load(source, Path::new("docs"));
    editor.setEditable(true);
    window.makeFirstResponder(Some(editor));
    select(editor, 21);
    unsafe { editor.insertNewline(None) };
    assert_eq!(
        editor.string().to_string(),
        source.replace("Draw", "Draw\n- [ ] ")
    );
    assert_eq!(editor.selectedRange(), NSRange::new(28, 0));
    unsafe { editor.insertNewline(None) };
    assert_eq!(editor.string().to_string(), source.replace("Draw", "Draw\n\n"));

    for (source, place) in [("one", 3), ("one two", 3), ("# head\n\ntext", 6)] {
        edit(window, editor, source);
        select(editor, place);
        unsafe { editor.insertNewline(None) };
        assert_eq!(editor.selectedRange(), NSRange::new(place + 2, 0));
        unsafe { editor.deleteBackward(None) };
        assert_eq!(editor.source(), source, "one key takes back one Enter");
        assert_eq!(editor.selectedRange(), NSRange::new(place, 0));
    }

    editor.load(source, Path::new("docs"));
    editor.setEditable(true);
    select(editor, 21);
    unsafe { editor.insertLineBreak(None) };
    assert_eq!(editor.string().to_string(), source.replace("Draw", "Draw\\\n  "));
    editor.undoManager().unwrap().undo();
    assert_eq!(editor.string().to_string(), source);

    unsafe { editor.insertText_replacementRange(&NSString::from_str(""), NSRange::new(11, 10)) };
    let height = |location: usize| {
        let storage = unsafe { editor.textStorage() }.unwrap();
        let key = unsafe { NSParagraphStyleAttributeName };
        let style = unsafe { storage.attribute_atIndex_effectiveRange(key, location, std::ptr::null_mut()) };
        style
            .unwrap()
            .downcast::<NSParagraphStyle>()
            .unwrap()
            .minimumLineHeight()
    };
    assert_eq!(height(11), 12.0);
    select(editor, 8);
    assert_eq!(height(11), 12.0, "the caret changes no heights");

    for source in ["abc", "abc\n\ndef"] {
        edit(window, editor, source);
        select(editor, 3);
        unsafe { editor.insertNewline(None) };
        unsafe { editor.insertNewline(None) };
        let written = editor.source();
        let bottom = || {
            let manager = editor.textLayoutManager().unwrap();
            manager.ensureLayoutForRange(&manager.documentRange());
            manager.usageBoundsForTextContainer().size.height
        };
        let before = bottom();
        for command in [
            sel!(moveUp:),
            sel!(moveUp:),
            sel!(moveUp:),
            sel!(moveDown:),
            sel!(moveDown:),
        ] {
            let _: () = unsafe { msg_send![editor, doCommandBySelector: command] };
            assert_eq!(bottom(), before, "an arrow key moves only the caret");
        }
        assert_eq!(editor.source(), written);
    }
}

fn check_cut_line(window: &NSWindow, editor: &Editor) {
    let pasteboard = NSPasteboard::generalPasteboard();
    let kind = unsafe { NSPasteboardTypeString };
    let before = pasteboard.stringForType(kind);
    let table = "| a | b |\n|---|---|\n| c | d |\n| e | f |\n";
    for (source, place, cut, left) in [
        ("one\ntwo\nthree\n", 5, "two\n", "one\nthree\n"),
        ("one\r\ntwo\r\n", 1, "one\r\n", "two\r\n"),
        ("one\ntwo", 7, "two", "one\n"),
        ("one\n\ntwo", 4, "\n", "one\ntwo"),
        ("# He**a**d\n\ntext", 6, "# He**a**d\n", "\ntext"),
        ("- one\n- two\n", 3, "- one\n", "- two\n"),
        (table, 22, "| c | d |\n", "| a | b |\n|---|---|\n| e | f |\n"),
        (
            table,
            2,
            "| a | b |\n",
            "|  |  |\n|---|---|\n| c | d |\n| e | f |\n",
        ),
    ] {
        edit(window, editor, source);
        select(editor, place);
        unsafe { editor.cut(None) };
        assert_eq!(editor.source(), left);
        assert_eq!(pasteboard.stringForType(kind).unwrap().to_string(), cut);
        assert_eq!(editor.selectedRange().length, 0);
        editor.undoManager().unwrap().undo();
        assert_eq!(editor.source(), source, "one undo brings the line back");
    }

    edit(window, editor, "one\ntwo\nthree\n");
    select(editor, 1);
    unsafe { editor.cut(None) };
    unsafe { editor.cut(None) };
    assert_eq!(editor.source(), "three\n", "the next line follows");

    let item = NSMenuItem::new(editor.mtm());
    unsafe { item.setAction(Some(sel!(cut:))) };
    let may_cut = || -> bool { unsafe { msg_send![editor, validateMenuItem: &*item] } };
    assert!(may_cut(), "the menu lets the shortcut through");
    select(editor, 6);
    assert!(!may_cut(), "the empty end has no line");
    unsafe { editor.cut(None) };
    assert_eq!(editor.source(), "three\n");
    select(editor, 1);
    editor.setEditable(false);
    unsafe { editor.cut(None) };
    assert_eq!(editor.source(), "three\n", "reading changes nothing");

    pasteboard.clearContents();
    if let Some(before) = before {
        pasteboard.setString_forType(&before, kind);
    }
}

fn edit(window: &NSWindow, editor: &Editor, source: &str) {
    editor.load(source, Path::new("docs"));
    editor.setEditable(true);
    window.makeFirstResponder(Some(editor));
}

fn check_unusual_text(window: &NSWindow, editor: &Editor) {
    for source in [
        "\u{feff}# a\n",
        "a\0b\u{1}\u{b}\u{c}\u{1b}\u{7f}\n",
        "- a\r\n\t- b\r\n",
        "- a\r\t- b\r",
        "x\u{2028}y\u{2029}z\u{85}w\u{a0}\u{200b}\u{202e}\u{feff}\u{fffc}",
        "",
    ] {
        edit(window, editor, source);
        assert_eq!(editor.source(), source);
    }

    edit(window, editor, "");
    unsafe { editor.insertNewline(None) };
    assert_eq!(editor.source(), "\n");
    edit(window, editor, "");
    unsafe { editor.insertLineBreak(None) };
    assert_eq!(editor.source(), "\n");

    edit(window, editor, "a\r\n\r\nb\r\n");
    select(editor, 3);
    unsafe { editor.insertNewline(None) };
    assert_eq!(editor.source(), "a\r\n\r\n\r\nb\r\n");

    edit(window, editor, "ab\n\n- [ ] one\n- [ ] two\n");
    select(editor, 2);
    let marked = NSString::from_str("にほんご");
    let nowhere = NSRange::new(NSNotFound as usize, 0);
    unsafe {
        editor.setMarkedText_selectedRange_replacementRange(&marked, NSRange::new(4, 0), nowhere);
    }
    assert!(editor.hasMarkedText());
    assert!(editor.toggle_task(18));
    assert_eq!(editor.source(), "abにほんご\n\n- [ ] one\n- [x] two\n");
    assert!(!editor.smartInsertDeleteEnabled());
}

fn check_resizing(window: &NSWindow, editor: &Editor) {
    let original = window.frame().size;
    window.setAlphaValue(0.0);
    window.setIgnoresMouseEvents(true);
    window.orderFrontRegardless();
    let draw = || NSRunLoop::currentRunLoop().runUntilDate(&NSDate::dateWithTimeIntervalSinceNow(0.01));
    draw();
    editor.load(&include_str!("../docs/example.md").repeat(3), Path::new("docs"));
    let scroll = editor.enclosingScrollView().unwrap();
    let clip = scroll.contentView();
    let top_line = || {
        let manager = editor.textLayoutManager().unwrap();
        let point = NSPoint::new(100.0, clip.bounds().origin.y - 48.0 + 0.5);
        let fragment = manager.textLayoutFragmentForPosition(point).unwrap();
        let document = manager.documentRange().location();
        manager.offsetFromLocation_toLocation(&document, &fragment.rangeInElement().location())
    };
    editor.setEditable(true);
    window.makeFirstResponder(Some(editor));
    for round in 0..12 {
        select(editor, round * 1_733 % 9_000);
        clip.scrollToPoint(NSPoint::new(0.0, (round * 2_971 % 7_000) as f64));
        for _ in 0..4 {
            clip.scrollToPoint(NSPoint::new(0.0, clip.bounds().origin.y + 150.0));
            scroll.reflectScrolledClipView(&clip);
            draw();
            assert!(blank_height(editor) < 1.0, "blank after scrolling, round {round}");
        }
        let line = top_line();
        scroll.viewWillStartLiveResize();
        editor.viewWillStartLiveResize();
        for width in [960.0, 700.0, 420.0, 640.0, 1300.0, original.width] {
            let height = if width == original.width {
                700.0
            } else {
                400.0 + width / 3.0
            };
            window.setContentSize(NSSize::new(width, height));
            draw();
            let started = Instant::now();
            while blank_height(editor) >= 1.0 {
                let blank = blank_height(editor);
                assert!(
                    started.elapsed() < Duration::from_secs(5),
                    "{blank} pt stay blank after resizing, round {round}, width {width}"
                );
                draw();
            }
            assert_eq!(
                top_line(),
                line,
                "the top line moved, round {round}, width {width}"
            );
            let container = unsafe { editor.textContainer() }.unwrap().size().width;
            let expected = editor.frame().size.width.min(800.0);
            assert_eq!(
                container, expected,
                "text must follow the window while it is dragged"
            );
        }
        editor.viewDidEndLiveResize();
        scroll.viewDidEndLiveResize();
        assert_eq!(top_line(), line, "the top line moved on release, round {round}");
        draw();
        assert_eq!(
            top_line(),
            line,
            "the top line moved after release, round {round}"
        );
        assert!(
            blank_height(editor) < 1.0,
            "blank after letting go, round {round}"
        );
    }
    window.setContentSize(original);
    window.orderOut(None);
}

fn shown_width(editor: &Editor) -> f64 {
    let frame = editor.frame();
    frame.size.width + frame.origin.x * 2.0
}

fn check_zoom(window: &NSWindow, editor: &Editor) {
    editor.load(&include_str!("../docs/example.md").repeat(3), Path::new("docs"));
    window.orderFrontRegardless();
    let draw = || NSRunLoop::currentRunLoop().runUntilDate(&NSDate::dateWithTimeIntervalSinceNow(0.02));
    let clip = editor.enclosingScrollView().unwrap().contentView();
    let manager = editor.textLayoutManager().unwrap();
    let top_line = || {
        let point = NSPoint::new(100.0, clip.bounds().origin.y - 48.0);
        let line = manager.textLayoutFragmentForPosition(point).unwrap();
        let start = line.rangeInElement().location();
        manager.offsetFromLocation_toLocation(&manager.documentRange().location(), &start)
    };
    let size = window.contentView().unwrap().frame().size;
    for steps in [4, 9, 14] {
        clip.scrollToPoint(NSPoint::ZERO);
        for _ in 0..steps {
            clip.scrollToPoint(NSPoint::new(0.0, clip.bounds().origin.y + 150.0));
            draw();
        }
        for zoom in [1.5, 2.5, 0.75, 1.15, 1.0] {
            let line = top_line();
            editor.set_zoom(zoom);
            assert_eq!(top_line(), line, "zoom {zoom} keeps the top line");
            draw();
            assert_eq!(top_line(), line, "zoom {zoom} keeps the top line after drawing");
            assert!(
                (shown_width(editor) - size.width / zoom).abs() < 1.0,
                "text wraps at {zoom}"
            );
            for width in [size.width - 200.0, size.width] {
                window.setContentSize(NSSize::new(width, size.height));
                assert_eq!(
                    top_line(),
                    line,
                    "width {width} at zoom {zoom} keeps the top line"
                );
                draw();
                assert_eq!(
                    top_line(),
                    line,
                    "width {width} at zoom {zoom} keeps it after drawing"
                );
                assert!(
                    (shown_width(editor) - width / zoom).abs() < 1.0,
                    "wraps to {width} at {zoom}"
                );
            }
        }
    }
    window.orderOut(None);
}

fn check_shown_range(editor: &Editor) {
    editor.load(&"много слов подряд ".repeat(2_000), Path::new(""));
    let clip = editor.enclosingScrollView().unwrap().contentView();
    clip.scrollToPoint(NSPoint::new(0.0, 4_800.0));
    let shown = editor.shown_range().unwrap();
    assert!(
        shown.location > 1_000,
        "a search inside a long paragraph starts on the screen, not at {}",
        shown.location
    );
    clip.scrollToPoint(NSPoint::ZERO);
}

fn check_system_habits(editor: &Editor) {
    assert!(!editor.isAutomaticQuoteSubstitutionEnabled());
    assert!(!editor.isAutomaticDashSubstitutionEnabled());
    assert!(!editor.isAutomaticTextReplacementEnabled());
    assert!(!editor.isAutomaticSpellingCorrectionEnabled());

    editor.load("a\u{202e}b\0c\n", Path::new(""));
    let manager = editor.textLayoutManager().unwrap();
    let start = manager.documentRange().location();
    let line = manager.textLayoutFragmentForLocation(&start).unwrap();
    let element = line.textElement().unwrap().downcast::<NSTextParagraph>().unwrap();
    let shown = element.attributedString().string().to_string();
    assert!(
        !shown.contains(['\u{202e}', '\0']),
        "hidden characters are replaced"
    );

    editor.load("ab", Path::new(""));
    editor.setEditable(true);
    let broken = [0x61_u16, 0xD800, 0x62];
    let units = NonNull::new(broken.as_ptr().cast_mut()).unwrap();
    let broken = unsafe { NSString::initWithCharacters_length(NSString::alloc(), units, broken.len()) };
    unsafe { editor.insertText_replacementRange(&broken, NSRange::new(2, 0)) };
    assert_eq!(editor.source(), "aba\u{fffd}b");
}

fn check_find(mtm: MainThreadMarker, editor: &Editor) {
    let source = "[a link](https://example.com)\n\n**bold**\n";
    editor.load(source, Path::new(""));
    let item = NSMenuItem::new(mtm);
    let perform = |action: NSTextFinderAction| {
        item.setTag(action.0);
        unsafe { editor.performTextFinderAction(Some(&item)) };
    };
    perform(NSTextFinderAction::ShowFindInterface);
    let address = source.find("example").unwrap();
    editor.show_found(NSRange::new(address, 7));
    assert_eq!(visible(editor), "[a link](https://example.com)\n\nbold\n");
    editor.show_found(NSRange::new(source.find("bold").unwrap(), 4));
    assert_eq!(visible(editor), "a link\n\n**bold**\n");
    perform(NSTextFinderAction::HideFindInterface);

    let pasteboard = NSPasteboard::pasteboardWithName(unsafe { NSPasteboardNameFind });
    let kind = unsafe { NSPasteboardTypeString };
    let before = pasteboard.stringForType(kind);
    editor.load("one two\n\nOne\n", Path::new(""));
    editor.setEditable(true);
    let window = editor.window().unwrap();
    let pause = || {
        let soon = NSDate::dateWithTimeIntervalSinceNow(0.5);
        NSRunLoop::currentRunLoop().runUntilDate(&soon);
    };
    let scroll = editor.enclosingScrollView().unwrap();
    let fill = |index: usize, text: &str| {
        let bar: Retained<NSView> = unsafe { msg_send![&*scroll, findBarView] };
        let field = &edit_fields(&bar)[index];
        editor.window().unwrap().makeFirstResponder(Some(field));
        let input = field.currentEditor().unwrap();
        unsafe {
            input.selectAll(None);
            let _: () = msg_send![&*input, insertText: &*NSString::from_str(text)];
            let _: () = msg_send![&*input, doCommandBySelector: sel!(insertNewline:)];
        }
        pause();
    };
    perform(NSTextFinderAction::ShowReplaceInterface);
    pause();
    fill(0, "one");
    fill(1, "1");
    perform(NSTextFinderAction::ReplaceAll);
    wait("the replacement", || editor.source() == "1 two\n\n1\n");
    editor.undoManager().unwrap().undo();
    wait("one undo to take all replacements back", || {
        editor.source() == "one two\n\nOne\n"
    });
    let table = "one\n\n| one | b |\n|---|---|\n|one|one|\n\none\n";
    for (text, in_cell, last) in [("1|2", "1\\|2", "1\\|2"), ("long\\", "long\\", "long\\ ")] {
        edit(&window, editor, table);
        fill(0, "one");
        fill(1, text);
        perform(NSTextFinderAction::ReplaceAll);
        let expected = format!("{text}\n\n| {in_cell} | b |\n|---|---|\n|{last}|{last}|\n\n{text}\n");
        wait("replacing to keep the cells", || editor.source() == expected);
    }
    perform(NSTextFinderAction::HideFindInterface);
    pasteboard.clearContents();
    if let Some(before) = before {
        pasteboard.setString_forType(&before, kind);
    }
}

fn edit_fields(view: &NSView) -> Vec<Retained<NSTextField>> {
    let mut fields = Vec::new();
    for child in view.subviews() {
        fields.extend(edit_fields(&child));
        if let Ok(field) = child.downcast::<NSTextField>()
            && field.isEditable()
        {
            fields.push(field);
        }
    }
    fields
}

fn check_long_code(window: &NSWindow, editor: &Editor) {
    let line = "let value = compute(12345);\n";
    grows_evenly(1_500, |lines| {
        edit(window, editor, &format!("```\n{}```\n", line.repeat(lines)));
        select(editor, 4);
        insert(editor, "x");
        let keys = (0..5).map(|_| {
            let started = Instant::now();
            insert(editor, "x");
            started.elapsed()
        });
        keys.min().unwrap()
    });
}

fn check_end_while_resizing(window: &NSWindow, editor: &Editor) {
    let original = window.contentView().unwrap().frame().size;
    window.setAlphaValue(0.0);
    window.setIgnoresMouseEvents(true);
    window.orderFrontRegardless();
    let words = "several words in a cell ".repeat(3);
    let rows: String = (0..30).map(|row| format!("| row {row} | {words} |\n")).collect();
    let table = format!("text\n\n| a | b |\n|---|---|\n{rows}\n");
    let source = (include_str!("../docs/example.md").to_owned() + &table).repeat(10);
    editor.load(&source, Path::new("docs"));
    let scroll = editor.enclosingScrollView().unwrap();
    let clip = scroll.contentView();
    let draw = || NSRunLoop::currentRunLoop().runUntilDate(&NSDate::dateWithTimeIntervalSinceNow(0.01));
    for share in [0.6, 0.85, 0.95] {
        clip.scrollToPoint(NSPoint::new(0.0, editor.frame().size.height * share));
        scroll.reflectScrolledClipView(&clip);
        draw();
        scroll.viewWillStartLiveResize();
        editor.viewWillStartLiveResize();
        for step in 0..24 {
            let width = f64::from(420 + step * 367 % 880);
            window.setContentSize(NSSize::new(width, 700.0));
            let started = Instant::now();
            draw();
            while blank_height(editor) >= 1.0 {
                let blank = blank_height(editor);
                assert!(
                    started.elapsed() < Duration::from_secs(3),
                    "{blank} pt stay blank at {share} of the text, width {width}"
                );
                draw();
            }
        }
        editor.viewDidEndLiveResize();
        scroll.viewDidEndLiveResize();
        draw();
    }
    window.setContentSize(original);
}

fn check_tables_while_resizing(window: &NSWindow, editor: &Editor) {
    let original = window.contentView().unwrap().frame().size;
    let scroll = editor.enclosingScrollView().unwrap();
    let words = "several words in a cell ".repeat(3);
    let rows: String = (0..30).map(|row| format!("| row {row} | {words} |\n")).collect();
    let table = format!("text\n\n| a | b |\n|---|---|\n{rows}\n");
    let source = table.repeat(20);
    let looks = || -> Vec<String> {
        let storage = unsafe { editor.textStorage() }.unwrap();
        let keys = unsafe {
            [
                NSParagraphStyleAttributeName,
                NSKernAttributeName,
                NSFontAttributeName,
            ]
        };
        (0..storage.length())
            .step_by(7)
            .map(|index| {
                let value = |key| {
                    let value =
                        unsafe { storage.attribute_atIndex_effectiveRange(key, index, std::ptr::null_mut()) };
                    value.map_or(String::new(), |value| {
                        let text: Retained<NSString> = unsafe { msg_send![&*value, description] };
                        text.to_string()
                    })
                };
                keys.map(value).join(" ")
            })
            .collect()
    };
    let resize = |width: f64| window.setContentSize(NSSize::new(width, original.height));
    let expected = |width: f64| {
        resize(width);
        editor.load(&source, Path::new("docs"));
        looks()
    };
    let narrow = expected(560.0);
    let wide = expected(1_000.0);
    let half = wide.len() / 2;
    assert_ne!(
        narrow[half..],
        wide[half..],
        "the width matters to the far tables"
    );

    let middle = NSRange::new(source.len() / 3, 0);
    for is_edited in [false, true] {
        edit(window, editor, &source);
        editor.scrollRangeToVisible(middle);
        scroll.viewWillStartLiveResize();
        editor.viewWillStartLiveResize();
        for width in [900.0, 700.0, 620.0, 560.0] {
            resize(width);
        }
        assert!(looks()[half..] != narrow[half..], "far tables wait for the end");
        if is_edited {
            editor.setSelectedRange(NSRange::new(0, 0));
            insert(editor, "x");
            editor.undoManager().unwrap().undo();
        }
        editor.viewDidEndLiveResize();
        scroll.viewDidEndLiveResize();
        window.makeFirstResponder(None);
        let soon = NSDate::dateWithTimeIntervalSinceNow(0.02);
        NSRunLoop::currentRunLoop().runUntilDate(&soon);
        wait("all tables to follow the window", || looks() == narrow);
        resize(1_000.0);
        assert!(looks() == wide, "a sudden change reaches every table at once");
    }
    window.setContentSize(original);
}

fn check_image_while_resizing(window: &NSWindow, editor: &Editor) {
    let source = include_str!("../docs/example.md");
    let original = window.frame().size;
    editor.load(source, Path::new("docs"));
    window.orderFrontRegardless();
    let scroll = editor.enclosingScrollView().unwrap();
    let clip = scroll.contentView();
    let manager = editor.textLayoutManager().unwrap();
    let draw = || NSRunLoop::currentRunLoop().runUntilDate(&NSDate::dateWithTimeIntervalSinceNow(0.004));
    let place = |needle: &str| {
        let start = editor
            .string()
            .rangeOfString(&NSString::from_str(needle))
            .location;
        let document = manager.documentRange().location();
        let location = manager
            .locationFromLocation_withOffset(&document, start as isize)
            .unwrap();
        manager.ensureLayoutForRange(&NSTextRange::initWithLocation(NSTextRange::alloc(), &location));
        let frame = manager
            .textLayoutFragmentForLocation(&location)
            .unwrap()
            .layoutFragmentFrame();
        (frame.origin.y + 48.0 - clip.bounds().origin.y, frame.size.height)
    };
    let scroll_to = |needle: &str, inside: f64| {
        for _ in 0..8 {
            clip.scrollToPoint(NSPoint::new(
                0.0,
                clip.bounds().origin.y + place(needle).0 + inside,
            ));
            scroll.reflectScrolledClipView(&clip);
            manager.textViewportLayoutController().layoutViewport();
            draw();
        }
    };
    let drag = |check: &dyn Fn(f64)| {
        scroll.viewWillStartLiveResize();
        editor.viewWillStartLiveResize();
        for step in (0..=52).chain((0..52).rev()) {
            let width = 960.0 - 7.0 * f64::from(step);
            window.setContentSize(NSSize::new(width, 760.0));
            check(width);
            draw();
            check(width);
        }
        editor.viewDidEndLiveResize();
        scroll.viewDidEndLiveResize();
        draw();
        check(0.0);
    };

    window.setContentSize(NSSize::new(960.0, 760.0));
    scroll_to("## Image", -20.0);
    let before = place("![Earth").0;
    drag(&|width| {
        let now = place("![Earth").0;
        assert!(
            (now - before).abs() < 2.0,
            "the image jumped from {before} to {now} at width {width}"
        );
    });

    scroll_to("![Earth", 12.0 + 210.0);
    let (top, height) = place("![Earth");
    window.setContentSize(NSSize::new(960.0, 760.0));
    scroll.viewWillStartLiveResize();
    editor.viewWillStartLiveResize();
    window.setContentSize(NSSize::new(420.0, 760.0));
    let (small_top, small_height) = place("![Earth");
    assert!(small_height < height, "the image shrinks with the column");
    let share = |top: f64, height: f64| -top / height;
    assert!(
        (share(top, height) - share(small_top, small_height)).abs() < 0.03,
        "the same part of the image stays"
    );
    editor.viewDidEndLiveResize();
    scroll.viewDidEndLiveResize();
    draw();
    window.setContentSize(original);
    window.orderOut(None);
}

fn blank_height(editor: &Editor) -> f64 {
    let visible = editor.visibleRect();
    let end = (visible.origin.y + visible.size.height).min(editor.frame().size.height - 48.0);
    let mut drawn: Vec<(f64, f64)> = editor
        .subviews()
        .iter()
        .filter(|view| view.class().name().to_bytes() == b"_NSTextContentView")
        .flat_map(|layer| {
            let edge = layer.frame().size.height;
            let lines = layer.subviews().to_vec().into_iter();
            lines.map(move |line| (line.frame(), edge))
        })
        .map(|(frame, edge)| (frame.origin.y, (frame.origin.y + frame.size.height).min(edge)))
        .filter(|(top, bottom)| top < bottom)
        .collect();
    drawn.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut position = visible.origin.y.max(48.0);
    let mut blank = 0.0;
    for (top, bottom) in drawn {
        if position < end && top > position {
            blank += top.min(end) - position;
        }
        position = position.max(bottom);
    }
    blank + (end - position).max(0.0)
}

fn check_tables(window: &NSWindow, editor: &Editor) {
    let source = "| Key | Действие |\n|---|--:|\n| **a** | b |\n| c | d |\n\nafter";
    edit(window, editor, source);
    let caret_at = |needle: &str| {
        editor.source()[..editor.source().find(needle).unwrap()]
            .encode_utf16()
            .count()
    };
    let place = |location: usize| {
        let rect = unsafe {
            editor.firstRectForCharacterRange_actualRange(NSRange::new(location, 1), std::ptr::null_mut())
        };
        rect.origin.x
    };
    assert_eq!(visible(editor).replace('\n', ""), "KeyДействиеabcdafter");
    assert!(
        (place(caret_at("c |")) - place(caret_at("Key"))).abs() < 1.0,
        "the first column is aligned"
    );
    let right_edge = |needle: &str| place(caret_at(needle) + 1);
    assert!(
        (right_edge("b |") - right_edge("d |")).abs() < 1.0,
        "the right column is aligned"
    );

    select(editor, caret_at("c |") + 1);
    insert(editor, "c ");
    insert(editor, "x");
    assert!(editor.source().contains("| cc x | d |"));
    assert!(
        (right_edge("b |") - right_edge("d |")).abs() < 1.0,
        "columns follow the typed text"
    );

    unsafe { NSTextInputClient::doCommandBySelector(&**editor, sel!(moveRight:)) };
    let caret = editor.selectedRange().location;
    unsafe { NSTextInputClient::doCommandBySelector(&**editor, sel!(moveLeft:)) };
    assert!(caret > editor.selectedRange().location);

    unsafe { editor.insertTab(None) };
    assert_eq!(editor.selectedRange().location, caret_at("d |") + 1);
    unsafe { editor.insertTab(None) };
    assert!(editor.source().ends_with("| cc x | d |\n|  |  |\n\nafter"));
    insert(editor, "e");
    assert!(editor.source().contains("| e |  |"));
    insert(editor, "|");
    assert!(
        editor
            .source()
            .starts_with("| Key |  | Действие |\n|---|---|--:|\n"),
        "a pipe adds a column"
    );
    editor.undoManager().unwrap().undo();
    unsafe { editor.insertNewline(None) };

    let wide = format!(
        "| a | b |\n|---|---|\n| one | {} |\n| x | y |\n",
        "много слов ".repeat(30)
    );
    edit(window, editor, &wide);
    window.makeFirstResponder(None);
    editor.setEditable(false);
    assert_eq!(
        visible(editor).trim(),
        "",
        "a wide table is drawn, not laid out as text"
    );
    let left = editor.textContainerOrigin().x + 80.0;
    click(
        window,
        editor,
        NSPoint::new(left + 2.0, 48.0 + 36.0 + 1.0 + 10.0),
        1,
    );
    assert!(editor.isEditable());
    let start = caret_at("one");
    assert!((start..=start + 3).contains(&editor.selectedRange().location));
    assert_eq!(
        visible(editor).trim(),
        "one",
        "only the cell with the caret is live text"
    );
    select(editor, start + 3);
    insert(editor, "!");
    unsafe { editor.insertTab(None) };
    assert!(
        visible(editor).trim().starts_with("много слов"),
        "the next cell comes alive"
    );
    let row = caret_at("one!");
    let (lines, height) = live_row(editor, row);
    assert!(
        lines > 2,
        "long text wraps inside its column, it takes {lines} lines"
    );
    window.makeFirstResponder(None);
    let (_, drawn_height) = live_row(editor, row);
    assert!(
        (height - drawn_height).abs() < 1.0,
        "the row keeps its height: {height} and {drawn_height}"
    );

    let row = "| c | d |";
    let small = format!("| a | b |\n|---|---|\n{row}\n");
    edit(window, editor, &small);
    select(editor, caret_at("d |") + 3);
    unsafe { editor.deleteBackward(None) };
    assert_eq!(
        editor.source(),
        "| a | b |\n|---|---|\n| c |  |\n",
        "one key press removes one letter"
    );
    edit(window, editor, &small);
    select(editor, caret_at("d |") + 3);
    insert(editor, "x");
    assert_eq!(
        editor.source(),
        "| a | b |\n|---|---|\n| c | dx |\n",
        "typing after the row goes into its last cell"
    );

    edit(window, editor, &small);
    select(editor, caret_at("c |") + 1);
    assert!(editor.paste_into_table(&format!("{row}\n")));
    assert_eq!(editor.source(), format!("| a | b |\n|---|---|\n{row}\n{row}\n"));
    assert_eq!(
        visible(editor).replace('\n', ""),
        "abcdcd",
        "a pasted copy of a row looks like a row"
    );
    edit(window, editor, &small);
    editor.setSelectedRange(NSRange::new(caret_at(row), 0));
    unsafe {
        let start = NSRange::new(caret_at(row), 0);
        editor.insertText_replacementRange(&NSString::from_str(&format!("{row}\n")), start);
    }
    assert_eq!(
        visible(editor).replace('\n', ""),
        "abcdcd",
        "a copy above the original is styled"
    );
    edit(window, editor, "**x** y\n\n**x** y\n");
    select(editor, 0);
    insert(editor, "**x** y\n\n");
    window.makeFirstResponder(None);
    assert_eq!(
        visible(editor),
        "x y\n\nx y\n\nx y\n",
        "a copy of a paragraph is styled"
    );

    check_table_commands(window, editor);
}

fn check_table_commands(window: &NSWindow, editor: &Editor) {
    let source = "| one | two |\n|---|---|\n| three | ! |\n";
    let start = |part: &str| source[..source.find(part).unwrap()].encode_utf16().count();
    let run = |part: &str, command: Sel| {
        edit(window, editor, source);
        editor.setSelectedRange(NSRange::new(start(part), part.encode_utf16().count()));
        unsafe { NSTextInputClient::doCommandBySelector(&**editor, command) };
        editor.source()
    };
    let new_row = format!("{source}|  |  |\n");
    assert_eq!(run("three", sel!(insertNewline:)), new_row);
    assert_eq!(
        run("one | two", sel!(insertNewline:)),
        source.replace("| three", "|  |  |\n| three")
    );
    assert_eq!(run("three", sel!(insertTab:)), source);
    assert_eq!(editor.selectedRange(), NSRange::new(start("!") + 1, 0));
    assert_eq!(run("one | two", sel!(insertTab:)), source);
    assert_eq!(editor.selectedRange(), NSRange::new(start("three") + 5, 0));
    for command in [
        sel!(deleteBackward:),
        sel!(deleteForward:),
        sel!(deleteWordBackward:),
        sel!(deleteToBeginningOfLine:),
    ] {
        assert_eq!(run("one | two", command), source.replace("one | two", " | "));
    }
    editor.undoManager().unwrap().undo();
    assert_eq!(editor.source(), source);

    let press = |location: usize, command: Sel| {
        edit(window, editor, source);
        select(editor, location);
        unsafe { NSTextInputClient::doCommandBySelector(&**editor, command) };
        editor.source()
    };
    let end = start("!") + 1;
    assert_eq!(press(end, sel!(insertNewlineIgnoringFieldEditor:)), new_row);
    assert_eq!(press(end, sel!(deleteWordBackward:)), source.replace('!', ""));
    assert_eq!(press(end, sel!(transpose:)), source);

    assert_eq!(press(end, sel!(deleteForward:)), source);
    assert_eq!(press(start("two"), sel!(deleteWordBackward:)), source);
    let middle = start("three") + 2;
    assert_eq!(
        press(middle, sel!(deleteToEndOfLine:)),
        source.replace("three", "th")
    );
    assert_eq!(
        press(middle, sel!(deleteToBeginningOfLine:)),
        source.replace("three", "ree")
    );
    press(start("one") + 3, sel!(moveRight:));
    assert_eq!(editor.selectedRange().location, start("two"));
    unsafe { NSTextInputClient::doCommandBySelector(&**editor, sel!(moveLeft:)) };
    assert_eq!(editor.selectedRange().location, start("one") + 3);
    edit(window, editor, source);
    select(editor, end);
    insert(editor, "\\");
    insert(editor, "|");
    assert_eq!(
        editor.source(),
        source.replace('!', "!\\|"),
        "an escaped pipe is text"
    );

    let replace = |part: &str, text: &str| {
        edit(window, editor, source);
        editor.setSelectedRange(NSRange::new(start(part), part.encode_utf16().count()));
        insert(editor, text);
        editor.source()
    };
    assert_eq!(replace("two", "\\"), source.replace("two", "\\"));
    let compact = "|a|b|\n|---|---|\n|c|d|\n";
    let over_compact = |change: &dyn Fn()| {
        edit(window, editor, compact);
        editor.setSelectedRange(NSRange::new(compact.find("c|d").unwrap(), 3));
        change();
        editor.source()
    };
    let delete = || unsafe { editor.deleteBackward(None) };
    assert_eq!(over_compact(&delete), compact.replace("c|d", "|"));
    assert_eq!(
        over_compact(&|| insert(editor, "x")),
        compact.replace("c|d", "x|")
    );
    let paste = || assert!(editor.paste_into_table("x"));
    assert_eq!(over_compact(&paste), compact.replace("c|d", "x|"));
    let words = "| a big cell | b |\n|---|---|\n";
    edit(window, editor, words);
    editor.setSelectedRange(NSRange::new(2, 1));
    insert(editor, "\\");
    assert_eq!(
        editor.source(),
        words.replace("a big", "\\ big"),
        "only the selected text goes"
    );
    assert_eq!(
        replace("| three | ! |", "x"),
        source.replace("| three | ! |", "| x |  |")
    );
    edit(window, editor, source);
    editor.setSelectedRange(NSRange::new(start("one"), "one | two".len()));
    let nowhere = NSRange::new(NSNotFound as usize, 0);
    unsafe {
        let text = NSString::from_str("´");
        editor.setMarkedText_selectedRange_replacementRange(&text, NSRange::new(1, 0), nowhere);
    }
    assert_eq!(editor.source(), source.replace("one | two", "´ | "));
    editor.unmarkText();
    let mixed = format!("text\n\n{source}\nafter\n");
    edit(window, editor, &mixed);
    let from = mixed.find("three").unwrap();
    editor.setSelectedRange(NSRange::new(from, mixed.find("ter").unwrap() - from));
    insert(editor, "x");
    assert_eq!(
        editor.source(),
        mixed.replace("three | !", "x | ").replace("after", "ter")
    );
    editor.undoManager().unwrap().undo();
    editor.undoManager().unwrap().undo();
    assert_eq!(editor.source(), mixed);

    assert_eq!(replace("one | two", "x"), source.replace("one | two", "x | "));
    assert_eq!(
        replace("three", "|"),
        "| one |  | two |\n|---|---|---|\n|  |  | ! |\n"
    );

    edit(window, editor, source);
    editor.setSelectedRange(NSRange::new(start("three"), 5));
    let pasteboard = NSPasteboard::pasteboardWithUniqueName();
    pasteboard.clearContents();
    pasteboard.setString_forType(&NSString::from_str("x\ny|z"), unsafe { NSPasteboardTypeString });
    let kind = unsafe { NSPasteboardTypeString };
    let is_read: bool = unsafe { msg_send![editor, readSelectionFromPasteboard: &*pasteboard, type: kind] };
    assert!(is_read);
    assert_eq!(editor.source(), source.replace("three", "x y\\|z"));
    let _: () = unsafe { msg_send![&*pasteboard, releaseGlobally] };
}

fn live_row(editor: &Editor, location: usize) -> (usize, f64) {
    let manager = editor.textLayoutManager().unwrap();
    let document = manager.documentRange().location();
    let location = manager
        .locationFromLocation_withOffset(&document, location as isize)
        .unwrap();
    manager.ensureLayoutForRange(&NSTextRange::initWithLocation(NSTextRange::alloc(), &location));
    let row = manager.textLayoutFragmentForLocation(&location).unwrap();
    (
        row.textLineFragments().len(),
        row.layoutFragmentFrame().size.height,
    )
}

fn segments(editor: &Editor, range: Range<usize>, kind: NSTextLayoutManagerSegmentType) -> Vec<(f64, f64)> {
    let manager = editor.textLayoutManager().unwrap();
    let document = manager.documentRange().location();
    manager.ensureLayoutForRange(&manager.documentRange());
    let place = |offset: usize| {
        manager
            .locationFromLocation_withOffset(&document, offset as isize)
            .unwrap()
    };
    let range = NSTextRange::initWithLocation_endLocation(
        NSTextRange::alloc(),
        &place(range.start),
        Some(&place(range.end)),
    )
    .unwrap();
    let found = RefCell::new(Vec::new());
    let collect = RcBlock::new(
        |_: *mut NSTextRange, frame: NSRect, _: f64, _: NonNull<NSTextContainer>| {
            if frame.size.width > 0.0 {
                let left = frame.origin.x - 80.0;
                found.borrow_mut().push((left, left + frame.size.width));
            }
            Bool::YES
        },
    );
    let options = NSTextLayoutManagerSegmentOptions::RangeNotRequired;
    manager.enumerateTextSegmentsInRange_type_options_usingBlock(&range, kind, options, &collect);
    drop(collect);
    found.into_inner()
}

fn check_writing_tools(window: &NSWindow, editor: &Editor) {
    edit(window, editor, "one\n\ntwo\n");
    for caret in [0, 2, 9] {
        editor.setSelectedRange(NSRange::new(caret, 0));
        let _: () = unsafe { msg_send![editor, updateWritingToolsSelection] };
    }
    let nothing: Option<&NSTextRange> = None;
    let collect =
        RcBlock::new(|_: *mut NSTextRange, _: NSRect, _: f64, _: NonNull<NSTextContainer>| Bool::YES);
    let manager = editor.textLayoutManager().unwrap();
    let _: () = unsafe {
        msg_send![
            &*manager,
            enumerateTextSegmentsInRange: nothing,
            type: NSTextLayoutManagerSegmentType::Standard,
            options: NSTextLayoutManagerSegmentOptions::RangeNotRequired,
            usingBlock: &*collect
        ]
    };
}

fn stop_if_stuck(what: &'static str) -> std::sync::mpsc::Sender<()> {
    let (done, wait) = std::sync::mpsc::channel::<()>();
    std::thread::spawn(move || {
        if wait.recv_timeout(Duration::from_secs(20)) == Err(std::sync::mpsc::RecvTimeoutError::Timeout) {
            eprintln!("stuck: {what}");
            std::process::abort();
        }
    });
    done
}

fn check_shrinking_text(window: &NSWindow, editor: &Editor) {
    let _done = stop_if_stuck("undoing a long paste");
    let line = "- item number 0000 of the list\n";
    for start in [0, 50, 150, 299] {
        edit(window, editor, &line.repeat(300));
        draw(window);
        unsafe { editor.moveToEndOfDocument(None) };
        draw(window);
        NSRunLoop::currentRunLoop().runUntilDate(&NSDate::dateWithTimeIntervalSinceNow(0.15));
        let added = NSString::from_str(&line.repeat(200));
        unsafe { editor.insertText_replacementRange(&added, NSRange::new(start * line.len(), 0)) };
        draw(window);
        editor.undoManager().unwrap().undo();
        draw(window);
        NSRunLoop::currentRunLoop().runUntilDate(&NSDate::dateWithTimeIntervalSinceNow(0.02));
        draw(window);
        assert_eq!(editor.string().length(), line.len() * 300);
    }
}

fn check_composing_over_text(mtm: MainThreadMarker) {
    let _done = stop_if_stuck("composing over a selection");
    let (window, editor) = open(mtm, "");
    window.setAlphaValue(0.0);
    window.orderBack(None);
    window.setContentSize(NSSize::new(635.0, 725.0));
    let row = "длинный текст в ячейке ".repeat(8);
    let table = format!("| Имя | Описание |\n|---|---|\n| короткое | {row} |\n| x | да |\n");
    edit(&window, &editor, &table.repeat(200));
    let part = |from: usize, to: usize| {
        let length = editor.string().length();
        let start = length * from / 1_000;
        NSRange::new(start, length * to / 1_000 - start)
    };
    let compose = |text: &str, range: NSRange| {
        let text = NSString::from_str(text);
        let end = NSRange::new(text.length(), 0);
        unsafe { editor.setMarkedText_selectedRange_replacementRange(&text, end, range) };
    };
    let refresh = || {
        editor.enclosingScrollView().unwrap().displayIfNeeded();
        window.displayIfNeeded();
    };
    let nowhere = NSRange::new(NSNotFound as usize, 0);
    let steps: [&dyn Fn(); 9] = [
        &|| compose("n", part(122, 661)),
        &|| unsafe { msg_send![&*editor, undo: None::<&AnyObject>] },
        &|| unsafe { msg_send![&*editor, redo: None::<&AnyObject>] },
        &|| compose("漢", part(580, 908)),
        &|| NSRunLoop::currentRunLoop().runUntilDate(&NSDate::dateWithTimeIntervalSinceNow(0.0)),
        &|| unsafe { editor.insertText_replacementRange(&NSString::from_str("語"), nowhere) },
        &|| compose("", part(577, 937)),
        &refresh,
        &|| editor.setSelectedRange(part(678, 984)),
    ];
    for step in steps {
        autoreleasepool(|_| step());
    }
    autoreleasepool(|_| refresh());
    window.orderOut(None);
}

fn check_search_back(window: &NSWindow, editor: &Editor) {
    edit(window, editor, "one\n\ntwo\n\nthree");
    let content = editor.textContentStorage().unwrap();
    let last = RefCell::new(None);
    let look = RcBlock::new(|element: NonNull<NSTextElement>| {
        let paragraph = unsafe { element.as_ref() }.downcast_ref::<NSTextParagraph>();
        *last.borrow_mut() = paragraph.map(|paragraph| paragraph.attributedString().string().to_string());
        Bool::NO
    });
    let back = NSTextContentManagerEnumerationOptions::Reverse;
    content.enumerateTextElementsFromLocation_options_usingBlock(None, back, &look);
    assert_eq!(
        last.borrow().as_deref(),
        Some("three"),
        "a search back starts at the end"
    );
}

fn check_undo_while_composing(window: &NSWindow, editor: &Editor) {
    let nowhere = NSRange::new(NSNotFound as usize, 0);
    let text = NSString::from_str("に");
    let source = "a line of text\n".repeat(300);
    let item = NSMenuItem::new(editor.mtm());
    unsafe { item.setAction(Some(sel!(undo:))) };
    let can_undo = || -> bool { unsafe { msg_send![editor, validateMenuItem: &*item] } };
    edit(window, editor, &source);
    assert!(!can_undo());
    for (start, length) in [(200, 4_000), (0, 0), (4_100, 400)] {
        edit(window, editor, &source);
        editor.setSelectedRange(NSRange::new(start, length));
        unsafe { editor.setMarkedText_selectedRange_replacementRange(&text, NSRange::new(1, 0), nowhere) };
        assert!(can_undo());
        while editor.undoManager().unwrap().canUndo() {
            let _: () = unsafe { msg_send![editor, undo: None::<&AnyObject>] };
            assert!(!editor.hasMarkedText());
            draw(window);
        }
        assert_eq!(editor.source(), source);
        let _: () = unsafe { msg_send![editor, redo: None::<&AnyObject>] };
        draw(window);
        assert!(editor.source().contains('に'));
    }
}

fn scroller(editor: &Editor) -> Retained<NSScroller> {
    editor.enclosingScrollView().unwrap().verticalScroller().unwrap()
}

fn check_still_scroller(window: &NSWindow, editor: &Editor) {
    let long = "A paragraph that takes several lines in the column. ".repeat(12);
    let source = format!("# Title\n\n{long}\n\n- item\n\n```\ncode\n```\n\n").repeat(40);
    edit(window, editor, &source);
    let scroll = editor.enclosingScrollView().unwrap();
    let clip = scroll.contentView();
    let bar = scroller(editor);
    draw(window);
    assert_eq!(bar.doubleValue(), 0.0);
    select(editor, 3);
    let mut last = 0.0;
    for _ in 0..80 {
        let bounds = clip.bounds();
        clip.scrollToPoint(NSPoint::new(0.0, bounds.origin.y + 100.0));
        scroll.reflectScrolledClipView(&clip);
        draw(window);
        assert!(bar.doubleValue() >= last, "the knob never steps back");
        last = bar.doubleValue();
    }
    assert!(last > 0.05 && last < 0.95, "{last}");
    let height = editor.frame().size.height;
    let shown = editor.shown_range().unwrap();
    select(editor, shown.location + shown.length / 2);
    draw(window);
    assert_ne!(
        editor.frame().size.height,
        height,
        "the system guesses the height anew"
    );
    assert!(
        (bar.doubleValue() - last).abs() < 0.002,
        "a click does not move the knob"
    );
    insert(editor, "x");
    draw(window);
    assert!(
        (bar.doubleValue() - last).abs() < 0.002,
        "and neither does typing"
    );
}

fn check_dragged_scroller(window: &NSWindow, editor: &Editor) {
    edit(window, editor, &include_str!("../docs/example.md").repeat(10));
    draw(window);
    let bar = scroller(editor);
    for share in [0.5, 0.1, 0.9, 1.0, 0.0] {
        editor.go_to_share(share);
        draw(window);
        assert!(
            (bar.doubleValue() - share).abs() < 0.02,
            "{share}: {}",
            bar.doubleValue()
        );
        let shown = editor.shown_range().unwrap();
        assert_eq!(shown.location == 0, share == 0.0);
        assert_eq!(shown.end() == editor.string().length(), share == 1.0);
    }
    let action = bar.action();
    let target = bar.target();
    assert!(action.is_some() && target.is_some());
    assert!(target.unwrap().downcast::<NSScrollView>().is_ok());
}

fn check_escaped_pipes(window: &NSWindow, editor: &Editor) {
    let source = "| a \\| b | c |\n|---|---|\n| x | y |\n";
    let inside = source.find("\\|").unwrap() + 1;
    let run = |range: NSRange, act: &dyn Fn()| {
        edit(window, editor, source);
        editor.setSelectedRange(range);
        act();
        let after = editor.source();
        editor.undoManager().unwrap().undo();
        assert_eq!(editor.source(), source);
        after
    };
    let at = |place: usize| NSRange::new(place, 0);
    let slash = NSRange::new(inside - 1, 1);
    let removed = source.replace("\\|", "");
    assert_eq!(
        run(at(inside), &|| insert(editor, "z")),
        source.replace("\\|", "z\\|")
    );
    assert_eq!(
        run(at(inside), &|| unsafe { editor.deleteBackward(None) }),
        removed
    );
    assert_eq!(
        run(at(inside + 1), &|| unsafe { editor.deleteBackward(None) }),
        removed
    );
    assert_eq!(
        run(at(inside - 1), &|| unsafe { editor.deleteForward(None) }),
        removed
    );
    assert_eq!(run(slash, &|| unsafe { editor.deleteBackward(None) }), removed);
    assert_eq!(run(slash, &|| unsafe { editor.cut(None) }), removed);
    assert_eq!(run(slash, &|| insert(editor, "z")), source.replace("\\|", "z"));

    let task = "- [ ] | a | b |\n  |---|---|\n  | c | d |\n";
    edit(window, editor, task);
    select(editor, task.find('d').unwrap() + 1);
    unsafe { editor.insertTab(None) };
    assert_eq!(
        editor.source(),
        format!("{task}  |  |  |\n"),
        "a task holds a whole table"
    );
    assert!(editor.toggle_task(0));
    assert!(editor.source().starts_with("- [x] | a | b |"));
}

fn check_copy_while_composing(window: &NSWindow, editor: &Editor) {
    edit(window, editor, "hello");
    editor.setSelectedRange(NSRange::new(0, 5));
    let nowhere = NSRange::new(NSNotFound as usize, 0);
    let text = NSString::from_str("に");
    unsafe { editor.setMarkedText_selectedRange_replacementRange(&text, NSRange::new(0, 1), nowhere) };
    let pasteboard = NSPasteboard::pasteboardWithUniqueName();
    pasteboard.clearContents();
    let types = editor.writablePasteboardTypes();
    let _: bool = unsafe { msg_send![editor, writeSelectionToPasteboard: &*pasteboard, types: &*types] };
    editor.unmarkText();
}

fn check_many_hidden_characters(window: &NSWindow, editor: &Editor) {
    let _done = stop_if_stuck("drawing hidden characters");
    edit(window, editor, &"\0".repeat(8_000));
    draw(window);
    let _: () = unsafe { msg_send![editor, prepareHints] };
    let hints = editor.hinted_areas().len();
    assert!(
        (1..1_000).contains(&hints),
        "only badges on screen have hints: {hints}"
    );
}

fn check_broken_cell_text(window: &NSWindow, editor: &Editor) {
    let source = "| a | b |\n|---|---|\n| c | d |\n";
    for text in ["x\ny", "x|y"] {
        edit(window, editor, source);
        select(editor, source.find('c').unwrap() + 1);
        insert(editor, text);
        let shown = editor.string().to_string();
        assert_eq!(shown.lines().count(), 3, "{text:?} breaks the row: {shown}");
        assert!(shown.contains("| d |"), "{shown}");
        assert_eq!(shown.replace("\\|", "").matches('|').count(), 9, "{shown}");
    }
    edit(window, editor, source);
    select(editor, source.find('c').unwrap() + 1);
    let pipe = NSAttributedString::from_nsstring(&NSString::from_str("|"));
    unsafe { editor.insertText_replacementRange(&pipe, editor.selectedRange()) };
    let rich = editor.string().to_string();
    edit(window, editor, source);
    select(editor, source.find('c').unwrap() + 1);
    insert(editor, "|");
    assert_eq!(
        rich,
        editor.string().to_string(),
        "both kinds of text are the same key"
    );
}

fn draw(window: &NSWindow) {
    let view = window.contentView().unwrap();
    view.layoutSubtreeIfNeeded();
    let area = view.bounds();
    if let Some(image) = view.bitmapImageRepForCachingDisplayInRect(area) {
        view.cacheDisplayInRect_toBitmapImageRep(area, &image);
    }
}

fn check_selection(window: &NSWindow, editor: &Editor) {
    let selection = NSTextLayoutManagerSegmentType::Selection;
    let code = "text\n\n```\nfirst\n\nlast\n```\n\n> quote\n";
    edit(window, editor, code);
    window.makeFirstResponder(None);
    let start = code.find("first").unwrap();
    let inside = segments(editor, start..code.find("last").unwrap() + 4, selection);
    assert_eq!(inside.len(), 3);
    for (left, right) in &inside {
        assert!(
            (left - 16.0).abs() < 0.5,
            "code is selected from its text: {left}"
        );
        assert!(*right <= 624.5, "the selection stays inside the card: {right}");
    }
    for (left, right) in segments(editor, 0..code.len(), selection) {
        assert!(
            left >= -0.5 && right <= 640.5,
            "outside the column: {left}..{right}"
        );
    }

    let source = "x\n\nab\u{200b}\n\nend\n";
    edit(window, editor, source);
    window.makeFirstResponder(None);
    let mut parts = segments(editor, 0..source.len() - 2, selection);
    parts.retain(|(_, right)| *right > 30.0);
    parts.sort_by(|a, b| a.0.total_cmp(&b.0));
    let covered = |x: f64| {
        parts
            .iter()
            .filter(|(left, right)| *left <= x && x <= *right)
            .count()
    };
    assert!(
        (1..90).all(|x| covered(f64::from(x)) == covered(1.0)),
        "a hole at a badge: {parts:?}"
    );

    let badge = "ab\u{200b}cd\n";
    edit(window, editor, badge);
    let glyphs = |range| segments(editor, range, NSTextLayoutManagerSegmentType::Standard)[0];
    let (after_badge, _) = glyphs(3..4);
    let (letter, _) = glyphs(4..5);
    let (before, _) = glyphs(2..3);
    assert!(
        after_badge - before > 60.0,
        "a selection after a badge starts after it"
    );
    assert!(
        (5.0..12.0).contains(&(letter - after_badge)),
        "and covers one letter"
    );
}

fn check_clicks(window: &NSWindow, editor: &Editor) {
    let left = editor.textContainerOrigin().x + 80.0;
    let table = "| Shortcut | Action | Name |\n|---|:---:|---:|\n| `a` | b | c |\n| x |  | Long name |\n";
    let content = |row: &str, part: &str| {
        let start = table.find(row).unwrap() + row.find(part).unwrap();
        start..=start + part.len()
    };
    let columns = [
        (2, "`a`"),
        (66, "`a`"),
        (100, "b"),
        (150, "b"),
        (185, "c"),
        (260, "c"),
        (500, "c"),
    ];
    for (x, part) in columns {
        edit(window, editor, table);
        click(
            window,
            editor,
            NSPoint::new(left + f64::from(x), 48.0 + 36.0 + 1.0 + 16.0),
            1,
        );
        let caret = editor.selectedRange();
        assert_eq!(caret.length, 0);
        assert!(
            content("| `a` | b | c |", part).contains(&caret.location),
            "a click at {x} goes to {part}, not to {}",
            caret.location
        );
        insert(editor, "z");
        let changed = editor
            .source()
            .lines()
            .nth(2)
            .unwrap()
            .split('|')
            .nth(1 + ["`a`", "b", "c"].iter().position(|cell| *cell == part).unwrap())
            .unwrap()
            .to_owned();
        assert!(
            changed.contains('z'),
            "typing after a click at {x} changes {part}: {changed}"
        );
    }

    let app = NSApplication::sharedApplication(MainThreadMarker::new().unwrap());
    let words = "word ".repeat(40);
    let narrow =
        "| Left | Mid | Right |\n|---|:---:|---:|\n| a | b | c |\n| long text | long text | long text |\n";
    let wide = format!("| Left | Mid | Right |\n|---|---|---|\n| {words} | {words} | {words} |\n");
    for table in [narrow, &wide] {
        edit(window, editor, table);
        let row = 48.0 + 14.0;
        let from = if table == narrow { 60.0 } else { 100.0 };
        let [up, drag, down] = [
            (NSEventType::LeftMouseUp, 4.0),
            (NSEventType::LeftMouseDragged, 4.0),
            (NSEventType::LeftMouseDown, from),
        ]
        .map(|(kind, x)| mouse(window, editor, kind, NSPoint::new(left + x, row), 1));
        app.postEvent_atStart(&up, true);
        app.postEvent_atStart(&drag, true);
        editor.mouseDown(&down);
        app.discardEventsMatchingMask_beforeEvent(NSEventMask::LeftMouseUp, None);
        let selected = editor.selectedRange();
        let cell = table.find("Left").unwrap();
        assert!(selected.length > 0, "a drag selects text");
        assert!(
            selected.location >= cell && selected.end() <= cell + 4,
            "a drag inside a cell stays in it: {selected:?}"
        );
    }

    let tabs = "Head one | Head two | Head three\n---|:---:|---:\na\t|\tb\t|\tc\nd | e | f\n";
    edit(window, editor, tabs);
    window.makeFirstResponder(None);
    let place = |part: &str| {
        let start = tabs.find(part).unwrap();
        segments(editor, start..start + 1, NSTextLayoutManagerSegmentType::Standard)[0]
    };
    let ((_, tabbed), (_, spaced)) = (place("c\n"), place("f\n"));
    assert!(
        (tabbed - spaced).abs() < 1.0,
        "tabs keep the columns: {tabbed}, {spaced}"
    );

    let quoted = "- \u{200b}a\n";
    edit(window, editor, quoted);
    select(editor, 3);
    unsafe { NSTextInputClient::doCommandBySelector(&**editor, sel!(deleteWordBackward:)) };
    assert_eq!(editor.source(), "- a\n", "the list marker stays");

    let source = "ab\u{200b}cd n\u{200d}m\n";
    edit(window, editor, source);
    let row = 48.0 + 12.0;
    let (letter, end) = segments(editor, 3..4, NSTextLayoutManagerSegmentType::Standard)[0];
    click(window, editor, NSPoint::new(left + letter + 1.0, row), 1);
    assert_eq!(
        editor.selectedRange().location,
        3,
        "before the letter after a badge"
    );
    click(window, editor, NSPoint::new(left + end - 1.0, row), 1);
    assert_eq!(editor.selectedRange().location, 4, "after that letter");
    select(editor, 3);
    unsafe { editor.deleteBackward(None) };
    assert_eq!(editor.source(), source.replace('\u{200b}', ""));
    for text in [
        source.to_owned(),
        format!("| a |\n|---|\n| {} |\n", source.trim_end()),
    ] {
        edit(window, editor, &text);
        select(editor, text[..text.find('m').unwrap()].encode_utf16().count());
        unsafe { editor.deleteBackward(None) };
        assert_eq!(
            editor.source(),
            text.replace('\u{200d}', ""),
            "only the badge goes"
        );
        editor.undoManager().unwrap().undo();
        assert_eq!(editor.source(), text);
    }
}

fn check_hints(window: &NSWindow, editor: &Editor) {
    let areas = |height: f64| -> Vec<NSRect> {
        let areas = editor.trackingAreas();
        let rects = areas.iter().map(|area| area.rect());
        rects.filter(|rect| rect.size.height == height).collect()
    };
    let left = || editor.textContainerOrigin().x + 80.0;
    edit(window, editor, "ab\u{200b}cd \u{7}\n\nplain\n");
    let badge = || segments(editor, 2..3, NSTextLayoutManagerSegmentType::Standard)[0];
    let is_whole = |area: &NSRect, (start, end): (f64, f64)| {
        (area.origin.x - left() - start).abs() < 2.0 && (area.size.width - end + start).abs() < 3.0
    };
    wait("hints of both badges before the pointer comes", || {
        let shown = areas(20.0);
        shown.len() == 2 && is_whole(&shown[0], badge())
    });
    insert(editor, "xx");
    let size = window.contentView().unwrap().frame().size;
    window.setContentSize(NSSize::new(size.width + 200.0, size.height));
    let start = badge().0;
    wait("hints to follow edits and resizing", || {
        let shown = areas(20.0);
        shown.len() == 2 && shown[0].origin.x > left() + start
    });
    window.setContentSize(size);
    edit(window, editor, "plain\n");
    wait("old hints to go", || areas(20.0).is_empty());

    let wide = format!("| a | b |\n|---|---|\n| x\u{200b}y | {} |\n", "word ".repeat(60));
    edit(window, editor, &wide);
    window.makeFirstResponder(None);
    wait("one hint for the badge in a drawn cell", || {
        let shown = areas(24.0);
        shown.len() == 1 && shown[0].origin.x > left() + 5.0 && shown[0].size.width < 100.0
    });

    edit(
        window,
        editor,
        "text\n\n![Earth **rise**](assets/earthrise.jpg)\n\n![](assets/earthrise.jpg)\n",
    );
    wait("the hint of the image with a description, and no other", || {
        let hints = editor.hinted_areas();
        hints.len() == 1 && hints[0].1 == "Earth rise"
    });
    let hints = editor.hinted_areas();
    let (area, text) = &hints[0];
    assert_eq!(text, "Earth rise");
    assert!(area.size.height > 300.0 && (area.origin.x - left()).abs() < 1.0);
}

fn drag(window: &NSWindow, editor: &Editor, from: NSPoint, to: NSPoint) -> NSRange {
    let app = NSApplication::sharedApplication(MainThreadMarker::new().unwrap());
    app.postEvent_atStart(&mouse(window, editor, NSEventType::LeftMouseUp, to, 1), true);
    app.postEvent_atStart(&mouse(window, editor, NSEventType::LeftMouseDragged, to, 1), true);
    editor.mouseDown(&mouse(window, editor, NSEventType::LeftMouseDown, from, 1));
    app.discardEventsMatchingMask_beforeEvent(NSEventMask::LeftMouseUp, None);
    editor.selectedRange()
}

fn check_wide_table_drags(window: &NSWindow, editor: &Editor) {
    let words = "word ".repeat(40);
    let words = words.trim();
    let table =
        format!("| Left | Middle | Right |\n|---|---|---|\n| one {words} | two {words} | three {words} |\n");
    let source = format!("{table}\nafter\n");
    let at = |part: &str| source.find(part).unwrap();
    let left = editor.textContainerOrigin().x + 80.0;
    let header = 48.0 + 14.0;
    let body = 48.0 + 36.0 + 1.0 + 16.0;
    edit(window, editor, &source);
    let ends: Vec<f64> = (0..640)
        .map(f64::from)
        .filter(|x| {
            click(window, editor, NSPoint::new(left + x, body), 1);
            let caret = editor.selectedRange().location;
            [at("two"), at("three")].contains(&caret)
        })
        .collect();
    let second = ends[0].max(100.0) + 20.0;
    let third = ends[ends.len() - 1];

    let run = |from: (f64, f64), to: (f64, f64)| {
        edit(window, editor, &source);
        let place = |(x, y): (f64, f64)| NSPoint::new(left + x, y);
        let found = drag(window, editor, place(from), place(to));
        (found.location, found.end())
    };
    let forward = run((1.0, body), (second + 40.0, body));
    assert_eq!(forward.0, at("one"), "the selection starts under the pointer");
    let into_second = at("two") + 1..at("two") + 24;
    assert!(into_second.contains(&forward.1), "and ends under it: {forward:?}");
    let backward = run((second + 40.0, body), (1.0, body));
    assert_eq!(backward, forward, "both directions select the same");
    let rows = run((third, body), (1.0, header));
    assert_eq!(rows.0, at("Left"));
    assert!((at("three")..at("three") + 3).contains(&rows.1), "{rows:?}");
    let lines = run((1.0, body), (1.0, body + 48.0));
    assert!(lines.1 > lines.0 + 10, "wrapped lines of a cell: {lines:?}");
    let (first_cell, end) = lines;
    assert!(end < source[first_cell..].find('|').unwrap() + first_cell);

    run((1.0, body), (second + 40.0, body));
    unsafe { editor.deleteBackward(None) };
    let row = editor.source().lines().nth(2).unwrap().to_owned();
    assert_eq!(row.matches('|').count(), 4, "deleting keeps the grid");
    editor.undoManager().unwrap().undo();
    assert_eq!(editor.source(), source);

    let styled = format!("| a | b |\n|---|---|\n| see **bold** {words} | {words} |\n");
    let bold = styled.find("bold").unwrap();
    let shown = |x: f64| NSPoint::new(left + x, body);
    let place = (0..120).map(f64::from).find(|&x| {
        edit(window, editor, &styled);
        click(window, editor, shown(x), 1);
        editor.selectedRange().location == bold + 1
    });
    let place = place.unwrap();
    edit(window, editor, &styled);
    let jitter = drag(window, editor, shown(place), shown(place + 0.5));
    assert_eq!(
        jitter,
        NSRange::new(bold + 1, 0),
        "a trembling hand selects nothing"
    );
    edit(window, editor, &styled);
    let part = drag(window, editor, shown(place), shown(place + 14.0));
    assert_eq!(part.location, bold + 1);
    assert!(
        (1..=3).contains(&part.length),
        "markers stay hidden while dragging: {part:?}"
    );

    edit(window, editor, &source);
    let third_line = body + 48.0;
    let inside = drag(
        window,
        editor,
        NSPoint::new(left + 60.0, third_line),
        NSPoint::new(left - 10.0, third_line),
    );
    assert!(
        inside.location > at("one") + 8,
        "a drag past the edge stays on its line: {inside:?}"
    );
}

fn check_quote_marks(window: &NSWindow, editor: &Editor) {
    for (source, bars) in [
        (">>>>> text\n", vec![0.0, 20.0, 40.0, 60.0, 80.0]),
        ("> > text\n", vec![0.0, 20.0]),
        ("> text\n", vec![0.0]),
        ("> - text\n", vec![0.0]),
        ("- > text\n", vec![0.0]),
        ("- >> text\n", vec![0.0, 20.0]),
        ("> - > text\n", vec![0.0, 44.0]),
        ("10. > text\n", vec![0.0]),
        ("10. >> text\n", vec![0.0, 20.0]),
    ] {
        edit(window, editor, source);
        let glyph = |at: usize| segments(editor, at..at + 1, NSTextLayoutManagerSegmentType::Standard)[0].0;
        let text = source.find("text").unwrap();
        select(editor, text + 2);
        let hidden = glyph(text);
        select(editor, 0);
        assert!((glyph(text) - hidden).abs() < 0.5, "the text of {source:?} moves");
        for ((mark, _), bar) in source.match_indices('>').zip(bars) {
            let place = glyph(mark) - bar;
            assert!(
                (3.0..9.0).contains(&place),
                "{source:?}: a mark is {place} from its bar"
            );
        }
        let caret_at = |at: usize| {
            select(editor, at);
            let caret = NSRange::new(at, 0);
            let rect = unsafe { editor.firstRectForCharacterRange_actualRange(caret, std::ptr::null_mut()) };
            let place = editor.convertPoint_fromView(window.convertRectFromScreen(rect).origin, None);
            place.x - editor.textContainerOrigin().x - 80.0
        };
        for (mark, _) in source.match_indices('>') {
            let before = caret_at(mark);
            assert!(
                (before - glyph(mark)).abs() < 1.0,
                "{source:?}: the caret before {mark}"
            );
            let after = caret_at(mark + 1) - glyph(mark);
            assert!(
                (8.0..=20.5).contains(&after),
                "{source:?}: the caret after {mark} is at {after}"
            );
        }
    }
}

fn check_quotes_in_items(window: &NSWindow, editor: &Editor) {
    for source in [
        "10. > text\n",
        "10. >> text\n",
        "10.\t> text\n",
        "10. > ```\n    > text\n    > ```\n",
    ] {
        edit(window, editor, source);
        for caret in [source.len(), 4] {
            select(editor, caret);
            let (_, end) = segments(editor, 0..3, NSTextLayoutManagerSegmentType::Standard)[0];
            assert!(
                (-8.0..=0.0).contains(&end),
                "{source:?}: with the caret at {caret} the number ends {end} from the bar"
            );
        }
    }
}

fn check_quoted_blocks(window: &NSWindow, editor: &Editor) {
    let cases = [
        ("> ```\n> code\n> ```\n", 6, "code"),
        (">> | a | b |\n>> |---|---|\n>> | c | d |\n", 26, "c"),
        (">> | a | b |\n>> |---|---|\n>> | c | d |\n", 26, "d"),
        ("> > - [x] a\n", 0, "a"),
        (">>>  a\n", 0, "a"),
        (">>> a\n>> b\n", 6, "b"),
    ];
    for (source, prefix, part) in cases {
        edit(window, editor, source);
        let at = source.find(part).unwrap();
        let place = || segments(editor, at..at + 1, NSTextLayoutManagerSegmentType::Standard)[0].0;
        select(editor, source.len());
        let before = place();
        select(editor, prefix);
        assert!(
            (place() - before).abs() < 1.0,
            "{part} in {source:?} moves from {before} to {}",
            place()
        );
    }
}

fn check_margin_clicks(window: &NSWindow, editor: &Editor) {
    let left = editor.textContainerOrigin().x + 80.0;
    let caret_after = |source: &str, x: f64, y: f64| {
        window.makeFirstResponder(None);
        editor.load(source, Path::new("docs"));
        window.makeFirstResponder(Some(editor));
        click(window, editor, NSPoint::new(x, y), 1);
        let caret = editor.selectedRange();
        assert_eq!(caret.length, 0);
        caret.location
    };
    for (source, y) in [
        ("> - one\n> - two\n", 90.0),
        ("> - one\n> - two\n", 76.0),
        ("- one\n  - two\n", 90.0),
        ("- one\n\t- two\n", 90.0),
        ("9. one\n10. two\n", 90.0),
        ("> one\n> two\n", 84.0),
        ("> one\n> > two\n", 84.0),
        ("- one\n  two\n", 84.0),
        ("    one\n    two\n", 92.0),
        ("> one\n>\n", 78.0),
        ("> one\n>", 78.0),
    ] {
        let start = source.find("two").unwrap_or(source.trim_end().len());
        for x in [2.0, left - 60.0, left - 14.0, left - 1.0] {
            assert_eq!(
                caret_after(source, x, y),
                start,
                "{source:?}: a click at {x}, {y}"
            );
            window.makeFirstResponder(None);
            let hidden = visible(editor);
            window.makeFirstResponder(Some(editor));
            assert_eq!(visible(editor), hidden, "{source:?}: markers stay hidden");
        }
    }

    let source = "- one\n- two\n";
    let second = source.find("two").unwrap();
    assert_eq!(
        caret_after(source, left, 74.0),
        2,
        "a gap belongs to the nearest line"
    );
    assert_eq!(caret_after(source, left, 77.0), second);
    let code = "    code\n\ntext\n";
    assert_eq!(caret_after(code, left + 16.0, 71.0), 4, "the padding below code");

    caret_after(source, left, 90.0);
    unsafe { editor.moveLeft(None) };
    assert_eq!(editor.selectedRange().location, second - 1);
    click(window, editor, NSPoint::new(2.0, 90.0), 1);
    let caret = editor.selectedRange().location;
    assert_eq!(caret, second - 2, "a click reaches a marker that shows");

    caret_after(source, 2.0, 90.0);
    click(window, editor, NSPoint::new(2.0, 90.0), 2);
    let word = NSRange::new(second, 3);
    assert_eq!(editor.selectedRange(), word, "a double click selects the word");
    let margin = NSPoint::new(2.0, 90.0);
    let end = NSPoint::new(left + 200.0, 90.0);
    for (from, to) in [(margin, end), (end, margin)] {
        caret_after(source, left, 60.0);
        assert_eq!(
            drag(window, editor, from, to),
            word,
            "a drag leaves the marker out"
        );
    }

    caret_after(source, 2.0, 90.0);
    unsafe { editor.deleteBackward(None) };
    assert_eq!(editor.source(), "- one\ntwo\n");
}

fn check_keyboard_selection(window: &NSWindow, editor: &Editor) {
    let run = |source: &str, at: &str, commands: &[Sel]| {
        edit(window, editor, source);
        select(
            editor,
            source[..source.find(at).unwrap() + 2].encode_utf16().count(),
        );
        for command in commands {
            unsafe { NSTextInputClient::doCommandBySelector(&**editor, *command) };
        }
        editor.source()
    };
    let home = sel!(moveToBeginningOfLine:);
    let down = sel!(moveDownAndModifySelection:);
    let up = sel!(moveUpAndModifySelection:);
    let delete = sel!(deleteBackward:);
    let list = "- one\n- two\n- three";
    assert_eq!(run(list, "two", &[home, down, delete]), "- one\n- three");
    assert_eq!(run(list, "three", &[home, up, delete]), "- one\n- three");
    let quote = "> one\n> two\n> three";
    assert_eq!(run(quote, "two", &[home, down, delete]), "> one\n> three");
    let numbers = "1. one\n2. two\n3. three";
    assert_eq!(run(numbers, "two", &[home, down, delete]), "1. one\n3. three");
    let nested = "- a\n  - four\n  - five";
    run(nested, "four", &[home]);
    let anchor = editor.selectedRange().location;
    unsafe { NSTextInputClient::doCommandBySelector(&**editor, down) };
    assert_eq!(
        editor.selectedRange().location,
        anchor,
        "the start of a selection stays"
    );
    let hebrew = "- שלום עולם טוב\n- abc";
    edit(window, editor, hebrew);
    select(editor, 6);
    unsafe { NSTextInputClient::doCommandBySelector(&**editor, down) };
    assert_eq!(editor.selectedRange().location, 6);
}

fn check_copied_cells(window: &NSWindow, editor: &Editor) {
    let words = "word ".repeat(40);
    let source = format!(
        "| Имя | b | c |\n|---|---|---|\n| Код | `SF` 14 pt | {}**меньше** |\n| x | y | z |\n",
        words
    );
    let at = |part: &str| source[..source.find(part).unwrap()].encode_utf16().count();
    let kind = unsafe { NSPasteboardTypeString };
    let carry = |from: Range<usize>, to: Range<usize>| {
        edit(window, editor, &source);
        let pasteboard = NSPasteboard::pasteboardWithUniqueName();
        pasteboard.clearContents();
        editor.setSelectedRange(from.into());
        let types = editor.writablePasteboardTypes();
        let _: bool = unsafe { msg_send![editor, writeSelectionToPasteboard: &*pasteboard, types: &*types] };
        editor.setSelectedRange(to.into());
        let read: bool = unsafe { msg_send![editor, readSelectionFromPasteboard: &*pasteboard, type: kind] };
        assert!(read, "the copy is pasted");
        let _: () = unsafe { msg_send![&*pasteboard, releaseGlobally] };
        editor.source()
    };
    let row = at("Код")..at("меньше** |") + 8;
    assert_eq!(
        carry(row.clone(), row.clone()),
        source,
        "pasting over the copied cells changes nothing"
    );
    let half = carry(row.clone(), at("x | y")..at("x | y") + 5);
    assert!(
        half.ends_with("| Код | `SF` 14 pt | ")
            || half.lines().nth(3).unwrap().starts_with("| Код | `SF` 14 pt | "),
        "{half}"
    );
    let part = at("д | `SF`")..at("14 pt") + 2;
    assert_eq!(carry(part.clone(), part), source, "the same with parts of cells");
    let two_rows = at("14 pt")..at("| y |") + 3;
    assert_eq!(carry(two_rows.clone(), two_rows), source, "and with several rows");
    let line = at("| Код")..at("| x | y");
    assert_eq!(carry(line.clone(), line), source, "and with a whole row");
    let below = carry(row, at("z |") + 1..at("z |") + 1);
    assert_eq!(below.lines().nth(4), source.lines().nth(2), "a new row below");
    assert_eq!(below.lines().count(), 5);
    let letters = at("Код")..at("Код") + 2;
    let target = at("x | y")..at("x | y") + 1;
    assert!(
        carry(letters, target).contains("| Ко | y | z |"),
        "text of one cell is text"
    );
}

fn check_code_indent(window: &NSWindow, editor: &Editor) {
    let run = |source: &str, selection: Range<usize>, commands: &[Sel]| {
        edit(window, editor, source);
        editor.setSelectedRange(selection.into());
        for command in commands {
            unsafe { NSTextInputClient::doCommandBySelector(&**editor, *command) };
        }
        editor.source()
    };
    let (tab, back, enter) = (sel!(insertTab:), sel!(insertBacktab:), sel!(insertNewline:));
    let code = "```rust\nfn main() {\n  let a = 1;\n}\n```\n";
    let end = code.find(";").unwrap() + 1;
    assert_eq!(
        run(code, end..end, &[enter]),
        code.replace(";", ";\n  "),
        "Enter keeps the indent"
    );
    assert_eq!(run(code, end..end, &[enter, tab]), code.replace(";", ";\n    "));
    assert_eq!(
        run(code, end..end, &[enter, tab, back, back]),
        code.replace(";", ";\n")
    );
    editor.undoManager().unwrap().undo();
    assert_eq!(editor.source(), code, "undo brings the code back");
    let lines = code.find("fn").unwrap()..end;
    let shifted = code.replace("fn main", "  fn main").replace("  let", "    let");
    assert_eq!(run(code, lines.clone(), &[tab]), shifted);
    assert_eq!(
        run(code, lines, &[tab, back]),
        code,
        "both directions keep the selection"
    );
    let quoted = "> ```py\n>   abc\n> ```\n";
    let middle = quoted.find('b').unwrap();
    assert_eq!(
        run(quoted, middle..middle + 1, &[enter]),
        quoted.replace("abc", "a\n>   c")
    );
    let new = "```py\ndef f():";
    assert_eq!(
        run(new, new.len()..new.len(), &[enter, tab]),
        format!("{new}\n    ")
    );
    assert_eq!(run("a\n", 1..1, &[tab]), "a\t\n", "outside code Tab is a tab");
}

fn check_nested_items(window: &NSWindow, editor: &Editor) {
    let press = |commands: &[Sel]| {
        for command in commands {
            unsafe { NSTextInputClient::doCommandBySelector(&**editor, *command) };
        }
        editor.source()
    };
    let (tab, back, enter) = (sel!(insertTab:), sel!(insertBacktab:), sel!(insertNewline:));
    edit(window, editor, "text\n\n- one\n");
    select(editor, 11);
    assert_eq!(
        press(&[enter, tab]),
        "text\n\n- one\n  - \n",
        "Enter and Tab start a nested item"
    );
    assert_eq!(
        visible(editor),
        "text\n\none\n\n",
        "it looks like an item at once"
    );
    insert(editor, "two");
    assert_eq!(press(&[]), "text\n\n- one\n  - two\n");
    assert_eq!(press(&[enter, back]), "text\n\n- one\n  - two\n- \n");
    edit(window, editor, "- one\n- two\n- three\n");
    editor.setSelectedRange(NSRange::new(8, 10));
    assert_eq!(press(&[tab]), "- one\n  - two\n  - three\n");
    assert_eq!(press(&[back]), "- one\n- two\n- three\n");
    select(editor, 3);
    assert_eq!(
        press(&[tab]),
        "- one\n- two\n- three\n",
        "the first item has no parent"
    );
}

fn check_click_at_the_end(window: &NSWindow, editor: &Editor) {
    window.orderFrontRegardless();
    editor.load(include_str!("../docs/example.md"), Path::new("docs"));
    let clip = editor.enclosingScrollView().unwrap().contentView();
    let to_end = || {
        let mut far = clip.bounds();
        far.origin.y = 1_000_000.0;
        clip.scrollToPoint(clip.constrainBoundsRect(far).origin);
        NSRunLoop::currentRunLoop().runUntilDate(&NSDate::dateWithTimeIntervalSinceNow(0.02));
    };
    for _ in 0..8 {
        to_end();
    }
    let before = clip.bounds().origin.y;
    assert!(before >= editor.frame().size.height - clip.bounds().size.height);
    let place = NSPoint::new(300.0, before + clip.bounds().size.height - 200.0);
    click(window, editor, place, 1);
    assert_eq!(
        clip.bounds().origin.y,
        before,
        "a click at the end must not move the page"
    );
    window.orderOut(None);
}

fn check_ruler(window: &NSWindow, editor: &Editor) {
    editor.load(include_str!("../docs/example.md"), Path::new("docs"));
    window.orderFrontRegardless();
    let original = window.contentView().unwrap().frame().size;
    window.setContentSize(NSSize::new(1100.0, 700.0));
    let scroll = editor.enclosingScrollView().unwrap();
    let views = scroll.subviews();
    let ruler = views
        .iter()
        .find(|view| view.class().name().to_bytes() == b"MDVRuler")
        .unwrap();
    let show = || {
        let _: () = unsafe { msg_send![&*ruler, show] };
    };
    assert!(ruler.isHidden());
    let clip = scroll.contentView();
    clip.scrollToPoint(NSPoint::new(0.0, 300.0));
    show();
    assert!(ruler.isHidden(), "the ruler belongs to the top of the page");
    clip.scrollToPoint(NSPoint::ZERO);
    show();
    assert!(!ruler.isHidden());
    let event = |kind, x: f64, clicks| {
        let place = ruler.convertPoint_toView(NSPoint::new(x, 12.0), None);
        let flags = NSEventModifierFlags::Command;
        NSEvent::mouseEventWithType_location_modifierFlags_timestamp_windowNumber_context_eventNumber_clickCount_pressure(
            kind, place, flags, 0.0, window.windowNumber(), None, 0, clicks, 1.0,
        )
        .unwrap()
    };
    for text in ["", "\u{200b}".repeat(300).as_str(), "👋".repeat(300).as_str()] {
        editor.load(text, Path::new("docs"));
        assert!((4.0..24.0).contains(&editor.letter_width()), "{text:?}");
    }
    editor.load(include_str!("../docs/example.md"), Path::new("docs"));
    let item = NSMenuItem::new(MainThreadMarker::new().unwrap());
    let find = |action: NSTextFinderAction| {
        item.setTag(action.0);
        unsafe { editor.performTextFinderAction(Some(&item)) };
    };
    let _: () = unsafe {
        msg_send![&*ruler, windowLeft: &*NSNotification::notificationWithName_object(&NSString::from_str("x"), Some(window))]
    };
    assert!(ruler.isHidden(), "it leaves with the window");
    find(NSTextFinderAction::ShowFindInterface);
    show();
    assert!(ruler.isHidden(), "the find bar needs its place");
    find(NSTextFinderAction::HideFindInterface);
    show();
    window.setContentSize(NSSize::new(1200.0, 700.0));
    assert_eq!(
        ruler.frame().size.width,
        clip.frame().size.width,
        "it follows the window"
    );
    window.setContentSize(NSSize::new(1100.0, 700.0));
    let kept = std::rc::Rc::new(RefCell::new(Vec::new()));
    let seen = kept.clone();
    editor.on_column_change(move |width| seen.borrow_mut().push(width));
    let pull = |from: f64, to: f64| {
        show();
        ruler.mouseDown(&event(NSEventType::LeftMouseDown, from, 1));
        ruler.mouseDragged(&event(NSEventType::LeftMouseDragged, (from + to) / 2.0, 1));
        ruler.mouseDragged(&event(NSEventType::LeftMouseDragged, to, 1));
        assert_eq!(clip.bounds().origin.y, 0.0, "the page stays at the top");
        ruler.mouseUp(&event(NSEventType::LeftMouseUp, to, 1));
        editor.column()
    };
    assert_eq!(editor.column(), 640.0);
    assert_eq!(pull(870.0, 920.0), 740.0, "both edges move");
    assert!(ruler.isHidden(), "it goes away with the key");
    let left = editor.textContainerOrigin().x + 80.0;
    assert_eq!(left, (1100.0 - 740.0) / 2.0, "the column stays in the middle");
    assert_eq!(pull(180.0, 260.0), 580.0, "the left edge works the same way");
    assert_eq!(pull(870.0, 897.0), 640.0, "the usual width is easy to hit");
    assert_eq!(pull(870.0, 1090.0), 940.0, "as wide as the window");
    window.setContentSize(NSSize::new(1300.0, 700.0));
    assert_eq!(editor.column(), 1140.0, "a full column follows the window");
    window.setContentSize(NSSize::new(1100.0, 700.0));
    assert_eq!(pull(900.0, 100.0), 320.0, "there is a narrowest column");
    editor.set_zoom(1.5);
    let zoomed = pull(700.0, 775.0);
    assert!(
        (zoomed - 420.0).abs() < 2.0,
        "the zoom does not change the sense of a pull"
    );
    editor.set_zoom(1.0);
    show();
    ruler.mouseDown(&event(NSEventType::LeftMouseDown, 500.0, 2));
    assert_eq!(
        editor.column(),
        640.0,
        "a double click brings the usual width back"
    );
    assert_eq!(kept.borrow().last(), Some(&640.0));
    assert_eq!(kept.borrow().len(), 7, "the width is kept once for each pull");
    show();
    ruler.mouseDown(&event(NSEventType::LeftMouseDown, 870.0, 1));
    ruler.mouseDragged(&event(NSEventType::LeftMouseDragged, 920.0, 1));
    clip.scrollToPoint(NSPoint::new(0.0, 200.0));
    scroll.reflectScrolledClipView(&clip);
    assert_eq!(
        kept.borrow().last(),
        Some(&740.0),
        "a scroll ends the pull and keeps the width"
    );
    assert!(ruler.isHidden());
    clip.scrollToPoint(NSPoint::ZERO);
    editor.set_column_width(640.0);
    assert!((6.0..9.5).contains(&editor.letter_width()));
    window.setContentSize(original);
    window.orderOut(None);
}

fn check_below_table(window: &NSWindow, editor: &Editor) {
    let table = "| a | b |\n|---|---|\n| c | d |\n";
    let left = editor.textContainerOrigin().x + 80.0;
    for source in [table.to_owned(), table.replace('\n', "\r\n")] {
        for y in [170.0, 400.0] {
            edit(window, editor, &source);
            click(window, editor, NSPoint::new(left + 4.0, y), 1);
            let end = editor.string().length();
            assert_eq!(editor.selectedRange(), NSRange::new(end, 0), "a click at {y}");
        }
        let newline = if source.contains('\r') { "\r\n" } else { "\n" };
        insert(editor, "x");
        insert(editor, "y");
        assert_eq!(
            editor.source(),
            format!("{source}{newline}xy"),
            "text starts a paragraph"
        );
        while editor.undoManager().unwrap().canUndo() {
            editor.undoManager().unwrap().undo();
        }
        assert_eq!(editor.source(), source);
    }
    edit(window, editor, table);
    select(editor, table.len());
    insert(editor, "|");
    assert_eq!(editor.source(), format!("{table}|"), "a pipe continues the table");
    edit(window, editor, table);
    click(
        window,
        editor,
        NSPoint::new(left + 4.0, 48.0 + 36.0 + 1.0 + 16.0),
        1,
    );
    insert(editor, "x");
    assert!(
        editor.source().lines().nth(2).unwrap().contains('x'),
        "a click on the row stays in it"
    );
    let paste = |text: &str| {
        edit(window, editor, table);
        select(editor, table.len());
        let pasteboard = NSPasteboard::pasteboardWithUniqueName();
        pasteboard.clearContents();
        let kind = unsafe { NSPasteboardTypeString };
        pasteboard.setString_forType(&NSString::from_str(text), kind);
        let _: bool = unsafe { msg_send![editor, readSelectionFromPasteboard: &*pasteboard, type: kind] };
        let _: () = unsafe { msg_send![&*pasteboard, releaseGlobally] };
        editor.source()
    };
    assert_eq!(paste("  | c | d |\n"), format!("{table}| c | d |\n"));
    edit(window, editor, table);
    select(editor, table.len());
    insert(editor, " ");
    insert(editor, "hi");
    assert_eq!(
        editor.source(),
        format!("{table}\n hi"),
        "a space starts a paragraph too"
    );
    assert_eq!(paste("plain"), format!("{table}\nplain"));
    assert!(
        paste("\nplain").contains("|\n\n"),
        "a paragraph needs a blank line"
    );
    edit(window, editor, table);
    select(editor, table.len());
    unsafe { NSTextInputClient::doCommandBySelector(&**editor, sel!(deleteWordBackward:)) };
    assert_eq!(editor.source(), table.trim_end(), "the last pipe stays");
}

fn check_links(window: &NSWindow, editor: &Editor) {
    editor.load(
        "[site](https://a.b/c) https://d.e, [file](file:///etc/hosts)\n",
        Path::new("docs"),
    );
    let left = editor.textContainerOrigin().x + 80.0;
    let row = 48.0 + 14.0;
    let link = |x: f64| {
        editor
            .link_at(NSPoint::new(left + x, row))
            .map(|(_, target)| target)
    };
    let found: Vec<_> = (0..300).filter_map(|x| link(f64::from(x))).collect();
    assert!(found.contains(&"https://a.b/c".to_owned()));
    assert!(found.contains(&"https://d.e".to_owned()));
    assert!(found.iter().all(|target| target.starts_with("https://")));
    assert_eq!(link(-10.0), None);
    assert_eq!(link(500.0), None);

    let place = NSPoint::new(left + 5.0, row);
    let hover = |flags| {
        editor.mouseMoved(&mouse_with(
            window,
            editor,
            NSEventType::MouseMoved,
            place,
            0,
            flags,
        ))
    };
    hover(NSEventModifierFlags::Command);
    assert_eq!(NSCursor::currentCursor(), NSCursor::pointingHandCursor());
    for _ in 0..5 {
        NSRunLoop::currentRunLoop().runUntilDate(&NSDate::dateWithTimeIntervalSinceNow(0.005));
        assert_eq!(
            NSCursor::currentCursor(),
            NSCursor::pointingHandCursor(),
            "the hand must not flicker"
        );
        hover(NSEventModifierFlags::Command);
    }
    hover(NSEventModifierFlags::empty());
    assert_eq!(NSCursor::currentCursor(), NSCursor::IBeamCursor());
}

fn check_random_edits(window: &NSWindow, editor: &Editor) {
    let pieces = [
        "- ",
        "1. ",
        "- [ ] ",
        "> ",
        "\t",
        "\n",
        "\r\n",
        "\r",
        "```\n",
        "**a**",
        "`b`",
        "# ",
        "\0",
        "👋",
        "мир",
        "\u{2029}",
        "\u{200b}",
        "![x](assets/earthrise.jpg)",
        "| a | b |\n|---|---|\n| c | d |\n",
        "|",
        "===",
        "a\\\nb",
        "\n\n",
    ];
    let mut seed: u64 = 0x2545_F491_4F6C_DD1D;
    let mut below = |limit: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % limit as u64) as usize
    };
    for _ in 0..150 {
        let source: String = (0..=below(10)).map(|_| pieces[below(pieces.len())]).collect();
        edit(window, editor, &source);
        for _ in 0..6 {
            let length = editor.string().length();
            let place = editor
                .string()
                .rangeOfComposedCharacterSequencesForRange(NSRange::new(below(length + 1), 0));
            select(editor, place.location);
            match below(4) {
                0 => unsafe { editor.insertNewline(None) },
                1 => unsafe { editor.insertLineBreak(None) },
                2 => unsafe { editor.deleteBackward(None) },
                _ => insert(editor, pieces[below(pieces.len())]),
            }
        }
        let edited = editor.source();
        let shown = visible_styles(editor);
        let undo = editor.undoManager().unwrap();
        while undo.canUndo() {
            undo.undo();
        }
        assert_eq!(editor.source(), source, "undo brings the original back");
        while undo.canRedo() {
            undo.redo();
        }
        assert_eq!(editor.source(), edited, "redo brings the edits back");
        editor.load(&edited, Path::new("docs"));
        editor.setEditable(true);
        assert_eq!(
            visible_styles(editor),
            shown,
            "styles differ from a fresh load of {edited:?}"
        );
    }
}

fn visible_styles(editor: &Editor) -> String {
    let caret = editor.selectedRange();
    let window = editor.window().unwrap();
    window.makeFirstResponder(None);
    let shown = visible(editor);
    window.makeFirstResponder(Some(editor));
    editor.setSelectedRange(caret);
    shown
}

fn check_page_stays_still(window: &NSWindow, editor: &Editor) {
    editor.load(include_str!("../docs/example.md"), Path::new("docs"));
    editor.setEditable(true);
    window.makeFirstResponder(Some(editor));
    select(editor, 5);
    let manager = editor.textLayoutManager().unwrap();
    let viewport = manager.textViewportLayoutController();
    let scroll = editor.enclosingScrollView().unwrap();
    let clip = scroll.contentView();
    for step in 1..=14 {
        clip.scrollToPoint(NSPoint::new(0.0, f64::from(step) * 100.0));
        scroll.reflectScrolledClipView(&clip);
        viewport.layoutViewport();
    }
    let on_screen = |y: f64| {
        let top = clip.bounds().origin.y;
        let fragment = manager
            .textLayoutFragmentForPosition(NSPoint::new(200.0, top + y))
            .unwrap();
        let document = manager.documentRange().location();
        let start = fragment.rangeInElement().location();
        let location = manager.offsetFromLocation_toLocation(&document, &start);
        (location, (fragment.layoutFragmentFrame().origin.y - top).round())
    };
    let rows = [0.0, 200.0, 400.0, 600.0];
    let before = rows.map(on_screen);
    select(editor, usize::try_from(before[2].0).unwrap() + 1);
    assert_eq!(
        rows.map(on_screen),
        before,
        "moving the caret must not move the page"
    );

    editor.load(&"text **bold**\n\n".repeat(60), Path::new("docs"));
    viewport.layoutViewport();
    let paragraph = 36.0;
    let top = 48.0 + paragraph * 5.0 + 23.0;
    clip.scrollToPoint(NSPoint::new(0.0, top));
    scroll.reflectScrolledClipView(&clip);
    window.makeFirstResponder(Some(editor));
    click(window, editor, NSPoint::new(170.0, 60.0 + paragraph * 12.0), 1);
    assert!(visible(editor).contains("**"), "the click shows markers");
    let moved = clip.bounds().origin.y - top;
    assert_eq!(moved, 0.0, "a click leaves the page in place under a cut line");
}

fn blinking_gif() -> Vec<u8> {
    let mut bytes = b"GIF89a\x01\0\x01\0\x80\0\0\0\0\0\xff\xff\xff".to_vec();
    bytes.extend(b"\x21\xff\x0bNETSCAPE2.0\x03\x01\0\0\0");
    for pixel in [0x44, 0x4c] {
        bytes.extend(b"\x21\xf9\x04\0\x05\0\0\0\x2c\0\0\0\0\x01\0\x01\0\0\x02\x02");
        bytes.extend([pixel, 1, 0]);
    }
    bytes.push(0x3b);
    bytes
}

fn check_films(window: &NSWindow, editor: &Editor) {
    let path = std::env::temp_dir().join(format!("mdv-film-{}.gif", std::process::id()));
    std::fs::write(&path, blinking_gif()).unwrap();
    let film = format!("![]({})\n", path.display());
    edit(window, editor, &format!("{film}\n![](assets/earthrise.jpg)\n"));
    wait("the second frame", || editor.film_frames() == [1]);
    wait("the first frame again", || editor.film_frames() == [0]);

    edit(window, editor, &format!("{film}\n{}", "line\n\n".repeat(200)));
    wait("the film at the top", || editor.film_frames().len() == 1);
    editor.scrollRangeToVisible(NSRange::new(editor.string().length(), 0));
    wait("a film out of sight to stop", || editor.film_frames().is_empty());
    editor.scrollRangeToVisible(NSRange::new(0, 0));
    wait("the film to go on", || editor.film_frames().len() == 1);

    edit(window, editor, "![](assets/earthrise.jpg)\n");
    wait("a removed film to stop", || editor.film_frames().is_empty());
    std::fs::remove_file(path).unwrap();
}

fn check_image_clicks(window: &NSWindow, editor: &Editor) {
    editor.load(include_str!("../docs/example.md"), Path::new("docs"));
    let scroll = || {
        editor
            .enclosingScrollView()
            .unwrap()
            .contentView()
            .bounds()
            .origin
            .y
    };
    let source = editor.string();
    let start = source.rangeOfString(&NSString::from_str("![Earth")).location;
    editor.scrollRangeToVisible(NSRange::new(start, 1));
    let manager = editor.textLayoutManager().unwrap();
    manager.textViewportLayoutController().layoutViewport();
    let is_image = |y: f64| {
        let fragment = manager.textLayoutFragmentForPosition(NSPoint::new(200.0, y));
        fragment.is_some_and(|fragment| fragment.layoutFragmentFrame().size.height > 400.0)
    };
    let top = scroll();
    let row = (0..700).map(|step| top + f64::from(step)).find(|&y| is_image(y));
    let point = NSPoint::new(300.0, row.expect("the image is on screen") + 100.0);

    let before = editor.selectedRange();
    click(window, editor, point, 1);
    assert_eq!(
        editor.selectedRange(),
        before,
        "one click must not move the caret"
    );
    assert_eq!(scroll(), top, "one click must not scroll");

    click(window, editor, point, 2);
    assert_eq!(editor.selectedRange().location, start);
    assert_eq!(scroll(), top, "opening the source must not scroll");
    assert!(visible(editor).contains("](assets/earthrise.jpg)"));

    select(editor, source.rangeOfString(&NSString::from_str("Rule")).location);
    let clip = editor.enclosingScrollView().unwrap().contentView();
    let image_top = point.y - 100.0;
    clip.scrollToPoint(NSPoint::new(0.0, image_top + 130.0));
    manager.textViewportLayoutController().layoutViewport();
    click(window, editor, NSPoint::new(300.0, scroll() + 100.0), 2);
    assert_eq!(editor.selectedRange().location, start);
    let caret = NSRange::new(start, 0);
    let on_screen = unsafe { editor.firstRectForCharacterRange_actualRange(caret, std::ptr::null_mut()) };
    let in_window = window.convertRectFromScreen(on_screen);
    let row = editor.convertPoint_fromView(in_window.origin, None).y - scroll();
    assert!(
        (24.0..=60.0).contains(&row),
        "the source must be on screen, it is at {row}"
    );
}

fn click(window: &NSWindow, editor: &Editor, point: NSPoint, clicks: isize) {
    let app = NSApplication::sharedApplication(MainThreadMarker::new().unwrap());
    app.postEvent_atStart(
        &mouse(window, editor, NSEventType::LeftMouseUp, point, clicks),
        true,
    );
    editor.mouseDown(&mouse(window, editor, NSEventType::LeftMouseDown, point, clicks));
    app.discardEventsMatchingMask_beforeEvent(NSEventMask::LeftMouseUp, None);
}

fn mouse(
    window: &NSWindow,
    editor: &Editor,
    kind: NSEventType,
    point: NSPoint,
    clicks: isize,
) -> Retained<NSEvent> {
    mouse_with(window, editor, kind, point, clicks, NSEventModifierFlags::empty())
}

fn mouse_with(
    window: &NSWindow,
    editor: &Editor,
    kind: NSEventType,
    point: NSPoint,
    clicks: isize,
    flags: NSEventModifierFlags,
) -> Retained<NSEvent> {
    NSEvent::mouseEventWithType_location_modifierFlags_timestamp_windowNumber_context_eventNumber_clickCount_pressure(
        kind,
        editor.convertPoint_toView(point, None),
        flags,
        NSProcessInfo::processInfo().systemUptime(),
        window.windowNumber(),
        None,
        0,
        clicks,
        1.0,
    )
    .unwrap()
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
    editor.load(source, Path::new("docs"));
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
