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

- Every window has its own files, sidebar, palette and settings, joined in `Desk`. Windows know nothing of each other and meet only on disk. The delegate keeps the few common things in step: the text size, the column width, and the settings, which the front window reads for all, so that a mistake is reported once.
- Every tab has a text view of its own. Sharing one would mean putting the undo history, the caret and the scroll position aside on every switch, and AppKit ties undo to the view. A hidden view leaves the window and drops its drawing, which takes several times more memory than the text; a closed one is freed.
- A temporary tab passes its view on to the next file, so browsing hundreds of files creates one view.
- The preview of the palette is a page laid over the current one, not a tab: it leaves no trace in the tabs, the history or the recent files, and the page below keeps its place.
- The tabs lie in the title bar, where macOS drags the window by itself, before the app sees the press. The window is therefore made immovable while the pointer is over a tab, not when it is pressed.
- `Panel` is the window of the palette and of every question; `Palette` adds the field and the rows, `Question` the answers. A new dialog should be one of the two, so that keys and look stay the same. Questions run as a modal session: the code that asks waits for the answer, and saving, closing and reloading stay one straight path. Quitting is refused and files from Finder wait until the question is answered.
- Moving tabs run on the display link of the bar, which exists only while something moves: an idle app draws nothing.
- Only the files on screen are watched. The others are compared with the disk when they come to the front. Before a tab is closed or replaced, the app only looks whether its file can still be opened: if not, the tab holds the only copy.

## Threads

- AppKit objects stay on the main thread.
- Folder walks and content searches run in the background. A new query cancels the previous one, so typing never waits for results. Matching names is fast enough for the main thread: 2 to 4 ms for 10,000 files.
- Folders of a typed path are read in the background, because a network volume may not answer. `Enter` waits for the rows that belong to the typed text, or it would open a file of the previous one.
- The recent files are shown before anyone knows whether they still exist, because a panel that opens empty and then grows looks slow. The check runs in the background; files it misses leave the list and are left out from the start next time.
- File names are kept in memory and read again when the sidebar or the palette opens and, while one of them is open, when the app becomes active or the folder of the open file changes. File contents are not indexed: an index costs memory, and scanning Markdown files is fast enough without one.

## Git

- History comes from the `git` program. A library would be several times larger than the app, and a reader who has a repository has the program too. It is looked for in the usual places and not through `/usr/bin/git`, which offers to install the developer tools when they are missing.
- The app only reads: no locks, no hooks, no filters, no signature checks, and no download of missing objects, because the viewer never goes online and a repository from elsewhere must not start programs through its settings. That is why texts come from `cat-file` and not from `show`.
- A merge is one version, and the commits of its branch are not listed: put in one line by date, parallel changes would seem to undo each other.
- Git runs in the background. While a key is held, the strip follows at once, and only the last chosen version is shown.

## Files on disk

- Writes are atomic: the text goes to a temporary file next to the original, which then replaces it. A crash must not leave a half-written file. Permissions, extended attributes and symbolic links survive. If the folder is read-only or the file has hard links, it is overwritten in place, and a failed write puts the old text back.
- The temporary file gets the current modification time. Copying metadata brings the old one, and other programs would miss the change.
- Changes are found by comparing a hash of the content, not by time. Many programs touch files without changing them, and our own saves cause events too.
- `kqueue` watches the file and its folder. The folder is needed because most programs replace the file instead of writing into it. It waits on a thread of its own, so an idle app does nothing.
- Text must be UTF-8. A Markdown file in anything else is refused, and other files are shown as binary: a guessed encoding could damage the file on save. Files over 256 MB are refused too.

## App bundle

- `build.rs` puts the same `bundle/Info.plist` into the executable. Without it, macOS shows `mdv` in the menu bar when the app starts from a terminal, and keeps its preferences apart from those of the app.
- `bundle/build.sh` makes `target/MD Viewer.app`: the same `mdv` executable with an icon and a description. It is signed for this Mac only; giving it to others needs a developer certificate.
- Started from a terminal, `mdv` inside the bundle passes the file to the system with `open` and ends. A file that does not exist cannot be passed that way, so the app starts once more, cut off from the terminal. Outside a bundle, as with `cargo run`, it stays in the terminal. `MDV_STAYS=1` keeps it there from the bundle too.
- The app offers itself for Markdown files but does not claim to be the default. Which program opens them is the user's choice, made in Finder or with the button in the settings, see `docs/settings.md`. Started from a terminal, `mdv` offers the installed app, because only a bundle can open files.
- The minimum system is macOS 14: the caret relies on `NSTextInsertionIndicator`.

## Resource targets

| Metric | Target |
|---|---|
| Cold start to visible text | 200 ms |
| Memory with a typical file | 60 MB |
| CPU when idle | 0 % |
| App size | 5 MB |
| Palette response with 10,000 files | 16 ms |

These are limits to measure against in release builds, not measured results. A development build is slightly optimized, because without that scrolling drops frames and looks like a bug. Tests are not, because the ratio they check was chosen for plain builds. `cargo run --release --example bench` measures typing and opening. The tests have no time limits, because a busy computer would fail them; they check that four times the text does not take ten times as long, which catches work that grows as the square.
