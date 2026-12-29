# Architecture

## Stack

AppKit through `objc2`, with `NSTextView` as the editor. The system provides input methods, undo, selection, spell checking and VoiceOver. A web view costs too much memory, and a custom GPU renderer would mean rebuilding all of that by hand.

## Layers

- `src/core` is plain Rust: parsing, offsets, documents, workspace, search. It has no AppKit, so tests run without a window.
- `src/ui` is AppKit only. It depends on `core`, never the other way around.

## Data flow

1. An edit changes the Markdown source in the text view.
2. `core` parses the source into blocks and style ranges.
3. `ui` turns the ranges into text attributes for the affected blocks.

The source is the only copy of the text. Saving writes it as is, so opening and saving a file never changes a byte. AppKit drops a leading byte order mark, so the editor remembers it and `Editor::source` puts it back.

## Threads

- AppKit objects stay on the main thread.
- Folder walks and searches run in the background. A new query cancels the previous one, so typing never waits for results.
- File names are kept in memory. File contents are not indexed: an index costs memory, and scanning Markdown files is fast enough without one.

## Files on disk

- Writes are atomic: a crash must not leave a half-written file.
- When a file changes outside the app, it reloads and keeps the scroll position. With unsaved edits, the app asks instead.

## Resource targets

| Metric | Target |
|---|---|
| Cold start to visible text | 200 ms |
| Memory with a typical file | 60 MB |
| CPU when idle | 0 % |
| App size | 5 MB |
| Palette response with 10,000 files | 16 ms |

These are limits to measure against in release builds, not measured results.
