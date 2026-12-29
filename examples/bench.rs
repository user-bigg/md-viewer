use md_viewer::{
    core::{files, markdown},
    ui::editor::Editor,
};
use objc2::{MainThreadMarker, MainThreadOnly, rc::autoreleasepool};
use objc2_app_kit::{NSApplication, NSBackingStoreType, NSTextInputClient, NSWindow, NSWindowStyleMask};
use objc2_foundation::{NSPoint, NSRange, NSRect, NSSize, NSString};
use std::{
    path::Path,
    time::{Duration, Instant},
};

fn median(mut times: Vec<Duration>) -> f64 {
    times.sort();
    times[times.len() / 2].as_secs_f64() * 1000.0
}

fn time(count: usize, mut call: impl FnMut(usize)) -> f64 {
    median(
        (0..count)
            .map(|index| {
                let started = Instant::now();
                autoreleasepool(|_| call(index));
                started.elapsed()
            })
            .collect(),
    )
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let only = args.get(1).cloned().unwrap_or_default();
    let count: usize = args.get(2).map_or(21, |count| count.parse().unwrap());
    let mtm = MainThreadMarker::new().unwrap();
    NSApplication::sharedApplication(mtm);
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
    let words = "много разных слов ".repeat(8);
    let mixed = "# Title\n\n".to_owned() + &include_str!("../docs/example.md").repeat(130);
    let cases: Vec<(&str, String, usize)> = vec![
        (
            "large",
            "## Heading\n\nSome **bold** and `code` текст.\n\n".repeat(20_000),
            14,
        ),
        ("list", "- пункт **a** `b`\n".repeat(5_000), 10),
        (
            "table1000",
            format!(
                "| a | b |\n|---|---|\n{}",
                "| cell **x** | other |\n".repeat(1_000)
            ),
            3,
        ),
        (
            "wide200",
            format!(
                "| a | b | c |\n|---|---|---|\n{}",
                format!("| one | {words} | {words} |\n").repeat(200)
            ),
            33,
        ),
        ("mixed", mixed, 5),
        (
            "code5000",
            format!("```\n{}```\n", "let value = привет(1, 2, 3);\n".repeat(5_000)),
            10,
        ),
        (
            "rust5000",
            format!("```rust\n{}```\n", "let value = привет(1, 2, 3);\n".repeat(5_000)),
            14,
        ),
        ("example", include_str!("../docs/example.md").to_owned(), 30),
        (
            "plain5k",
            "Обычный абзац **текста** с `кодом`, в котором есть слова.\n\n".repeat(50),
            5,
        ),
    ];
    for (name, text, caret) in cases {
        if !only.is_empty() && only != name {
            continue;
        }
        let parse = time(7, |_| {
            std::hint::black_box(markdown::parse(&text));
        });
        let hash = time(7, |_| {
            std::hint::black_box(files::fingerprint(&text));
        });
        let load = time(3, |_| editor.load(&text, Path::new("docs")));
        window.makeFirstResponder(Some(&editor));
        editor.setEditable(true);
        editor.setSelectedRange(NSRange::new(caret, 0));
        let press = time(count, |_| unsafe {
            editor.insertText_replacementRange(&NSString::from_str("x"), editor.selectedRange())
        });
        let middle = caret + 1;
        let caret_move = time(count, |index| {
            editor.setSelectedRange(NSRange::new(middle + index % 2, 0))
        });
        println!(
            "{name:10} {:5} KB  parse {parse:6.2}  hash {hash:5.2}  load {load:7.2}  press {press:6.2}  caret {caret_move:6.2} ms",
            text.len() / 1024
        );
    }
}
