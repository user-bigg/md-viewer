# Architecture

## Stack

AppKit through `objc2`, with `NSTextView` as the editor. The system provides input methods, undo, selection, spell checking and VoiceOver. A web view costs too much memory, and a custom GPU renderer would mean rebuilding all of that by hand.

## Layers

- `src/core` is plain Rust: parsing, offsets, documents, workspace, search. It has no AppKit, so tests run without a window.
- `src/ui` is AppKit only. It depends on `core`, never the other way around.

## Data flow

1. An edit changes the Markdown source in the text view.
2. `core` parses the source into blocks and style ranges.
3. `ui` turns the ranges into text attributes, only for the lines whose look changed.

The source is the only copy of the text. Saving writes it as is, so opening and saving a file never changes a byte. AppKit drops a leading byte order mark, so the editor remembers it and `Editor::source` puts it back.

## Tabs

- Every window has its own files, sidebar, palette and settings, held together by `Desk`. Windows know nothing about each other and share data only through the disk. The delegate syncs the few things they have in common: the text size, the column width and the settings. The front window reads the settings for all of them, so a mistake is reported only once.
- Every tab has its own text view. Sharing one would mean saving and restoring the undo history, the caret and the scroll position on every switch, and AppKit ties undo to the view. A hidden view leaves the window and drops its drawing, which takes several times more memory than the text; a closed one is freed.
- A temporary tab passes its view on to the next file, so browsing hundreds of files creates one view.
- The palette preview is a page laid over the current one, not a tab: it leaves no trace in the tabs, the history or the recent files, and the page below keeps its place.
- The tabs sit in the title bar, where macOS starts dragging the window before the app sees the mouse press. The window is therefore made immovable as soon as the pointer is over a tab, not when the tab is pressed.
- `Panel` is the window behind the palette and every question; `Palette` adds the field and the rows, and `Question` adds the answers. A new dialog should be one of the two, so that the keys and the look stay the same. Questions run as a modal session: the code that asks waits for the answer, so saving, closing and reloading remain straight-line code. Until the question is answered, the app refuses to quit and files from Finder wait.
- Tab animations run on the bar's display link, which exists only while something is moving: an idle app draws nothing.
- Only the files on screen are watched. The others are compared with the disk when they come to the front. Before a tab is closed or replaced, the app only checks whether its file can still be opened: if not, the tab holds the only copy.

## Threads

- AppKit objects stay on the main thread.
- Folder walks and content searches run in the background. A new query cancels the previous one, so typing never waits for results. Name matching is fast enough for the main thread: 2 to 4 ms for 10,000 files.
- Folders in a typed path are read in the background, because a network volume may not respond. `Enter` waits for the rows that belong to the typed text; otherwise it would open a file from the previous list.
- Recent files are shown before the app knows whether they still exist, because a panel that opens empty and then grows looks slow. The check runs in the background; files it cannot find drop off the list and are left out from the start next time.
- File names are kept in memory. They are read again when the sidebar or the palette opens and, while either is open, when the app becomes active or the open file's folder changes. File contents are not indexed: an index costs memory, and scanning Markdown files is fast enough without one.

## Git

- History comes from the `git` program. A library would be several times larger than the app, and anyone who has a repository has the program too. The app looks for it in the usual places rather than going through `/usr/bin/git`, which offers to install the developer tools when they are missing.
- The app only reads: no locks, no hooks, no filters, no signature checks, and no downloading of missing objects. The viewer never goes online, and a repository from somewhere else must not be able to start programs through its settings. That is why file contents come from `cat-file` and not from `show`.
- A merge is one version, and the commits from its branch are not listed: lined up by date, parallel changes would seem to undo each other.
- Git runs in the background. While a key is held down, the strip keeps up, and only the last chosen version is shown.

## Files on disk

- Writes are atomic: the text goes to a temporary file next to the original, which then replaces it. A crash must not leave a half-written file. Permissions, extended attributes and symbolic links survive. If the folder is read-only or the file has hard links, it is overwritten in place, and a failed write puts the old text back.
- The temporary file gets the current modification time. Copying the metadata carries over the old one, and other programs would miss the change.
- Changes are detected by comparing a hash of the content, not the modification time. Many programs touch files without changing them, and our own saves cause events too.
- `kqueue` watches the file and its folder. The folder is needed because most programs replace the file instead of writing into it. It waits on its own thread, so an idle app does nothing.
- Text must be UTF-8. A Markdown file in anything else is refused, and other files are shown as binary: a guessed encoding could damage the file on save. Files over 256 MB are refused too.

## App bundle

- `build.rs` puts the same `bundle/Info.plist` into the executable. Without it, macOS shows `mdv` in the menu bar when the app starts from a terminal, and keeps its preferences separate from the app's.
- `bundle/build.sh` makes `target/MD Viewer.app`: the same `mdv` executable with an icon and a description. It is signed for this Mac only; distributing it to others requires a developer certificate.
- When started from a terminal, `mdv` inside the bundle passes the file to the system with `open` and exits. A file that does not exist cannot be passed that way, so the app starts a second copy of itself, detached from the terminal. Outside a bundle, as with `cargo run`, it stays attached to the terminal. `MDV_STAYS=1` keeps the bundled one attached too.
- The app offers itself for Markdown files but does not claim to be the default. Which program opens them is the user's choice, made in Finder or with the button in the settings (see `docs/settings.md`). When started from a terminal, `mdv` offers the installed app, because only a bundle can open files.
- The minimum version is macOS 14: the caret relies on `NSTextInsertionIndicator`.

## Resource targets

| Metric | Target |
|---|---|
| Cold start to visible text | 200 ms |
| Memory with a typical file | 60 MB |
| CPU when idle | 0 % |
| App size | 5 MB |
| Palette response with 10,000 files | 16 ms |

These are limits to measure release builds against, not measured results. Development builds are slightly optimized, because otherwise scrolling drops frames, which looks like a bug. Test builds are not, because the ratio they check was chosen for unoptimized builds. `cargo run --release --example bench` measures typing and opening. The tests have no time limits, because they would fail on a busy computer; instead, they check that four times the text does not take ten times as long, which catches quadratic work.
