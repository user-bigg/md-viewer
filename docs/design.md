# Design

The window is the document. No toolbar, status bar or mode switches. Tabs are the only thing besides the text, and only when several files are open. Everything else appears with a shortcut, instantly and without animation, and then goes away.

## Editing in place

- Text is always formatted. Inline markers (`**`, `` ` ``, `[]()`) are hidden. When the caret enters a formatted span, only that span shows its markers, in a pale color. The backslash of an escaped character, such as `\*` or `\|`, is a marker too.
- Every heading shows a single pale `#`, whatever its level; the text size shows the level. The other `#` characters appear only while the caret is in the heading, so the level stays editable. A heading underlined with `=` or `-` has no `#` in the file, so instead of one it shows a thin line across the column in place of those characters.
- The `#` hangs in the left margin, so heading text lines up with the body and never shifts. In a quote or a list it sits before the text.
- Clicking a bullet, a number, a quote bar or the margin puts the caret at the start of the text on that line, and dragging starts there too. The raw marker stays hidden, because the reader aims at the line, not at characters that are not on screen. `←` from the start of the text goes into the marker; while the caret is there, clicks can reach the marker as well. A click between two lines goes to the nearest one.
- Selecting text never reveals or hides markers: text must not move under the pointer. Copying gives the Markdown source. The selection covers the text column, not the margins. In code it stays inside the card, and in a table, inside the grid.
- Code blocks show their full source while the caret is inside.
- Tables are edited in place: cells are ordinary text, and the pipes stay hidden. The source never shows, whether the table is narrow or wide, and the grid does not move when the caret enters. Clicking the empty part of a cell puts the caret in that cell, not in the closest text. Clicking below a table that ends the file goes to the empty last line, and text typed there starts a paragraph instead of a new row.
- A file opens for reading: at the top, without a caret, and arrow keys scroll. Clicking the text places the caret and starts editing. Clicking a checkbox only toggles it, and clicking an image does nothing.
- `⌘E` turns the tab into a page for reading, with a small lock beside its name: no caret and no accidental edits, not even undo or checkboxes. Text can be selected and copied, and a plain click opens a link, because it cannot mean anything else there. The mode is set for each tab separately.

Editing keys are described in `docs/keys.md`.

## Typography

Spacing shows structure: the space inside an element is always smaller than the space around it. Lines are closer together than list items, items closer than paragraphs, and paragraphs closer than sections.

| Element | Size / line height, pt |
|---|---|
| Body, lists, quotes | 16 / 24, system font |
| Heading 1 | 28 / 36 semibold |
| Heading 2 | 22 / 28 semibold |
| Heading 3 | 18 / 24 semibold |
| Headings 4 to 6 | 16 / 24 semibold; 5 and 6 are gray |
| Code block | 14 / 20 monospaced |
| Inline code | 0.875 of the surrounding text |

| Spacing | pt |
|---|---|
| Between list items | 6 |
| Between paragraphs | 12 |
| Above a heading | 36 |
| Below a heading | 12 |
| Window edge to text, top | 48 |

- The column is centered and at most 640 pt wide (about 75 characters of Cyrillic or 88 of Latin text), unless the reader sets another width. Side margins are at least 80 pt, which leaves room for hanging markers. They shrink to 28 pt when the column would be narrower than 320 pt.
- One left edge. The heading `#`, bullets, numbers and checkboxes hang in the margin, and text lines up with text. Wrapped lines start under the text, not under the marker. Each nested list level moves 24 pt to the right, and each quote 20 pt.
- Multiple blank lines in the source all stay: the viewer never hides the structure of the file. Quotes, dashes and spaces stay as typed.

## Window and text size

The line at the top edge stays in place while the window is being resized, and returns to exactly the same spot when the window goes back to its old width. Text wraps to the new width at every step, so nothing changes when the mouse button is released. The window never shows blank areas. The scroller knob moves only when the page does: a click or a typed letter leaves it alone. An image moves only when the text above it wraps differently.

The window opens with the same size and position as last time. Both live in the system preferences, not in a file of our own; the system also brings the window back into view when its screen is gone.

`⌘+` scales the whole page: text, images, spacing and the column, which then wraps to fit the window. Proportions stay the same at every size. The text size is remembered in the same preferences. `⌘=` works like `⌘+`, without `⇧`. The sidebar and the palette keep the system size.

Point at the top of a page and hold `⌘`, and a ruler hangs from the edge of the window. Drag anywhere along it to make the column wider or narrower.

- It counts characters, not points: line length is what makes reading easy or hard, and it stays the same at every text size. The number is based on the letters in the open document.
- The tick marks stay still and the edges move, as on a real ruler. Ticks outside the column fade away, so the eye goes to the edges. During a drag, two lines run down from the edges and show where the text will end.
- Two dots mark the default width. The edges snap to it, and a double click restores it. When an edge is pulled to the side of the window, the column fills the window and resizes with it.
- `⌘` is for shortcuts first. The ruler appears, after a moment, only while the pointer is in the empty margin at the top, and pressing any other key dismisses it. If the pointer did not have to be there, every `⌘1` would make the ruler pop up.
- The width is kept in the system preferences next to the text size.

## Tabs

- The title bar is the same color as the page, so the window looks like one sheet. The tabs are plain words in it, all in one weight: a bold tab would be louder than the page. Only tabs whose pages are on screen get a gray highlight, because with several pages side by side the shade of the words alone does not show which are open. The highlight of the current tab is about twice as strong as the others, and all of them fade a little when another window is in front. The name of the current tab is pure white or black, so that it stays crisp on its highlight. The highlights are gray, not the accent color, which belongs to links and selected text. Between tabs hangs a thin line that fades at both ends and echoes the ruler: it shows where the folder of one tab ends and the name of the next begins. A single file is just a title.
- A hidden character in a file name shows as `�` everywhere, and a line break shows as a space, so that one name cannot look like another or stretch a message off the screen.
- Files with the same name show the first folder that tells them apart. A dot marks unsaved text and turns into a pale cross under the pointer. Space for it is always reserved, so nothing moves.
- Browsing must not leave a trail of tabs. A file opened from the sidebar, the palette or a link goes into a temporary tab, shown in italics, and the next one takes its place. An edit or a double click, on the tab or in the sidebar, keeps it. A file opened on purpose, from Finder or with `⌘O`, stays right away.
- New tabs go to the end, in the order they were opened. Drag a tab to move it, and the others make room; drag the empty part of the bar to move the window. A tab that was moved stays, like one that was edited.
- `⌘`-clicking a tab, or a file in the sidebar, shows its page beside the current one; `⌘`-clicking the tab again takes the page away, and a plain click goes back to one page. There is no fixed limit on pages: as many as fit at 320 pt each, about 40 characters per line. In a narrower window the rest wait and come back when it grows; the current page always shows. Commands go to the page that was clicked last, the one whose tab has the strongest highlight.
- The tab under the pointer gets a fainter highlight that glides from tab to tab. This, dragging and the version strip are the only motion that follows the hand: each can be interrupted halfway, and all are off when the system asks for less motion.
- Closing a tab returns to the one used before it, not to its neighbor. `⇧⌘T` brings a closed tab back to its old place.
- `⌘[` and `⌘]` step through the visited files, because links lead from one document to another. A file comes back at the line where the reader left it. A link to a heading is a step too: `⌘[` returns to the line with the link, and pages shown beside it stay open.
- Tabs shrink when they do not fit, down to a width that keeps their names apart. Then the row scrolls, with two fingers or the wheel. An arrow appears at each edge that hides more tabs, and only there; it scrolls the row by most of its width. The tabs fade out at the edge, so a cut-off name shows that the row goes on. Scrolling around opens nothing; the row returns to the current tab when another one is chosen.

## History

- `⇧⌘,` and `⇧⌘.`, the keys with `<` and `>`, step through the versions of the file in git. The old text covers the page and is read-only; the page itself, with its unsaved text and caret, waits underneath. `Esc` returns to it, and so does choosing a tab or opening the palette.
- The strip at the bottom has a tick for every commit and echoes the ruler: width is measured at the top, time at the bottom. A click or a drag along it chooses a version, and so do `←` and `→`. The ticks respond to clicks within 10 pt, where the pointer becomes a hand; the rest of the strip does nothing, so a click in the empty space does not jump to the last version. When there are many versions, the ticks are closer together, and when they do not fit, the ends fade. The tall tick flows to the chosen version like a wave through the ticks in between, at the same pace as the tabs, so the eye sees the direction and the distance. The page and the caption change at once: waiting for the motion would slow down reading.
- The strip, the date and the message start at the left edge of the text and never move, so the eye can stay on them while versions go by. The message is the first line of the commit message; the rest shows when the pointer rests on it. The last tick is the file as it is now.
- A bar in the margin marks paragraphs that changed in the version, and a short dash marks a place where text was only removed. A full diff would turn reading into reviewing. The color is a marsh green used only for changes: it must not be mistaken for a link or a search match. The first version has no marks, because everything in it is new.
- Going to another version keeps the same paragraph at the top of the page. If no change is in sight, the page scrolls to the nearest one. Only the present state of the file stays where the reader left it.
- `Enter`, or `Compare ↩` at the end of the strip, puts the file as it is now beside the old version: the past on the left, the present on the right. It is a view, not a tab: versions kept in tabs would have to be named, closed and guarded against saving. Only one side is old, because the question is almost always what happened to the text since then. The right page is the file itself, so a lost sentence can be copied from the left and pasted at once, and the comparison follows every edit.
- In the comparison, `←` and `→` still change the version, and the file stays where it is. `↑` and `↓` go from one change to the next, with the change at the same height on both pages unless one of them ends too early, and start over after the last one. A click on the counter does the same. The arrows belong to the old page; on the page of the file they move the caret as always. `Enter` goes back to one page, `Esc` to the file.
- Words that differ have a background: red for what is gone, green for what is new. A paragraph that was mostly rewritten is colored as a whole, because scraps of old words in a new sentence explain nothing. The bars in the margin have the same two colors.
- Both pages scroll together. The same line stands at the top of both, and while one side passes text that the other does not have, the other waits.
- Two pages need 640 pt. In a narrower window there is no comparison and no word about it.
- A file that git does not track has no history, and the keys do nothing.

## Elements

- The caret is as tall as the letters, from ascender to descender, and sits on the baseline: 19 pt in body text. It never stretches to the line height, so it stays the same next to wrapped lines, list items and blank lines. It changes only with the font: taller in headings, shorter in code.
- Code blocks sit on a soft card with 8 pt corners and 16 pt padding; indented code has 12 pt above and below. The fences live inside that padding, so revealing them does not move the code.
- Code with a known language after the fence is colored: keywords, strings, numbers, types, calls, keys, comments, and added and removed lines in a diff. Punctuation and names stay plain, so the colors show structure. Unknown languages and blocks without a language stay plain: guessing would often be wrong. The colors are GitHub's, because people who read Markdown know them and they are readable on both backgrounds.
- Inline code has a rounded background with 3 pt side padding.
- The mouse pointer is an arrow over checkboxes and images, because a click there does not place the caret. Over a link it is a hand while `⌘` is held. Everywhere else it is the text cursor.
- Quotes have a thin 2 pt gray bar that runs unbroken through the whole quote. It starts level with the letters, not with the line box. A nested quote adds its own bar. In a list item the bar sits between the marker and the text, because the quote is inside the item. While the caret is in the marker, each `>` sits next to its bar, and the text does not move.
- Tables have no frame, just a line under the header and thin lines between rows. Columns are as wide as their text, 28 pt apart, and the first one lines up with the body. If the table does not fit, text wraps inside its cells.
- Hidden characters show as a small badge with a yellow warning sign and a code: `\0`, `\x07`, `U+200B`. A file must not hide anything from its reader. Resting the pointer on a badge shows “Invisible character”, the same for all of them: the code on the badge is enough for anyone who wants to know more. This covers control characters, zero-width characters and text direction overrides, which lose their effect on screen. Tabs, no-break spaces and joined emoji are ordinary text.
- Links have a thin line under the text, at 40 % of the link color, with gaps around descenders. The line marks a link without relying on color alone and stays quieter than the text. It is always there: nothing changes on hover except the pointer.
- `⌘`-clicking opens a link; a plain click only places the caret, except in reading mode. `http`, `https` and `mailto` links open in the default app, links to Markdown files open in a tab, and links to headings, such as `#usage` or `guide.md#usage`, scroll to them. Heading anchors follow GitHub's rules, because that is where such links are written; `<a id>` works too. Nothing else opens: a document must not start apps or open other local files with a click. Bare `http://` and `https://` addresses are links too.
- An image is drawn when it stands alone in a one-line paragraph. Inside a sentence it shows its description, in italics. A missing or remote image does the same, because the viewer never goes online. So does an image that could freeze the page: one over 268 million pixels, or an SVG that copies its own parts more than 100,000 times. Images may live outside the document's folder, because `../assets` is common. Files not downloaded from iCloud count as remote, and so do files on network volumes, except the one the document is on.
- Images fit the column, up to 420 pt high. A single click does nothing, so the page never jumps. A double click shows the image's source above it, with the caret in the source. The page scrolls only if that line would be off screen, and leaves 24 pt above it. Resting the pointer on an image shows its description.
- GIFs play, because a frozen demo shows nothing. When the system asks for less motion, they stand still.
- Colors come from the system and follow its appearance, unless the settings choose light or dark. Apart from the colors of changes, there are four exceptions: the sidebar and the palette are plain grays, each a step away from the page, because the system tints its own materials with the wallpaper and the page is neutral; code has its own palette; links in dark mode are lighter and softer, because the system blue is too saturated there; and found text has its own colors. The accent and link colors are only for checked boxes and links. The matching letters in the palette stand out by contrast, like the current tab.
- Found text has a translucent yellow background with rounded corners, as tall as the letters. The current match is stronger than the rest. In dark mode the background is violet: a translucent yellow turns brown or olive there. The page is never dimmed. An edit clears the highlight until the next search.

## Files

- `⇧⌘N` opens another window, with its own tabs, projects and sidebar, a little below the first one. It starts with an empty page in the same folder, and the first file opened takes its place. The text size and the column width are the same in all windows. If a file opened from Finder is already open in a window, it comes up there. The same file can be open in two windows: a save in one reaches the other, like a change made by any other program.
- The sidebar and the palette open files in their own window. The sidebar is closed by default and reaches the top of the window. `⌘B` toggles it and moves keyboard focus there: arrow keys open files one after another.
- The folder of an open file is a project. A file outside the known projects adds its folder, and a folder goes away with its last tab, so there is no list of projects to maintain. It goes away only after the double-click interval has passed: rows must not move between two clicks. With several projects, the sidebar puts each one's name above its files, and clicking the name folds them; a single project needs no name. A folder inside a repository is named with its parent, `site/docs`, because `docs` alone could belong to anything. The sidebar lists `.md`, `.markdown` and `.mdown` files without their extensions, and the folders that contain them. If there are no such files, it stays empty.
- Hidden files, build caches, folders named `Library` and third-party code are left out: `node_modules`, `vendor`, `Pods` and the like bring in hundreds of readmes nobody asked for. Names that people also give to their own folders, such as `packages`, `deps` or `env`, are left out only if there is a trace of a package manager. If a file from a folder that was left out is opened on purpose, it counts as an outside file: its own folder joins as a project and goes away with it. For the home folder, anything above it and the top-level folders of the disk, only the top level is listed: walking them would take a long time and trigger permission prompts. The list stops at 20,000 files.
- The palette covers all projects and shows the folder next to the name. Until you type, it starts with the open tabs, whatever their file type, with the previous one on top: `⌘P` and `Enter` switch between two files. Once you type, it fuzzy-matches names and folders. Content search uses the same palette and opens the file at the match. It also sees unsaved text. It skips files not downloaded from iCloud, because reading them would download them. It shows up to 20 matches per file and 200 in all.
- The palette takes at most the upper half of the window, with 3 to 9 rows, and the lower half belongs to the text. The page is never pushed down to make room: the gap would change with the number of rows, and the page would jump while the reader types. A page chosen by name is positioned as it will be after `Enter`. A found line that is already visible below the palette moves nothing; any other is scrolled to two thirds of the way down the page, always the same spot, so the eye can wait there. `Enter` does not move the page.
- Near the beginning of a file there is nothing to scroll, and the palette may cover the found word. The word then shows through the palette in its own place for a second and fades, which shows where it is without moving anything. When the system asks for less motion, it disappears without fading.
- The page shows the selected file at once, `Enter` opens it, and `Esc` brings back the old page as it was, with its caret. Just opening the palette changes nothing. For a large file only the beginning is shown, because the preview must keep up with the arrow keys; files not downloaded from iCloud have no preview. Clicking the previewed page opens it.
- A capital letter in the query makes both searches case-sensitive.
- The selected row is gray, not the accent color, so the list stays quieter than the page.

## Shortcuts

Keep this list short. A new shortcut needs a strong reason. These are the defaults; they can be changed in the settings (see `docs/settings.md`).

| Keys | Action |
|---|---|
| `⌘N` / `⌘O` | new file / open a file |
| `⇧⌘N` | new window |
| `⇧⌘T` | reopen the closed tab |
| `⌃Tab` / `⌃⇧Tab` | next / previous tab |
| `⌘[` / `⌘]` | back / forward |
| `⌘P` | go to file |
| `⇧⌘F` | search in all files |
| `⌘F` | find in document |
| `⌘G` / `⇧⌘G` | next / previous match |
| `⇧⌘,` / `⇧⌘.` | older / newer version |
| `⌘B` | toggle the sidebar |
| `⌘S` | save |
| `⌘R` | rename the file |
| `⌘E` | reading mode |
| `⌘+` / `⌘−` / `⌘0` | text size |
| `⌘,` | open / close the settings |

`⌘B` belongs to the sidebar, so there is no shortcut for bold. Other standard keys, such as `⌘Z`, `⌘W` for a tab, `⇧⌘W` for the window and `⌘1` to `⌘9` for tabs, work as they do everywhere and are not listed.

## About

The About window is the standard one, with a link to the repository. The app never goes online, so it cannot tell that there is a new version; a year later the reader should still find where it came from.

## Questions

- A question looks like the palette and appears in the same place, so the eye knows where to look. `←`, `→` and `Tab` move between answers, `Enter` confirms, and `Esc` picks the answer that changes nothing.
- The usual answer is on the right and is preselected. It may replace text only if `⌘Z` can bring that text back; otherwise the safe answer is preselected.
- A question the reader did not trigger, such as one about a change on disk, can come up in the middle of typing. It ignores letters and `Enter` until the typing stops for a moment.

## Opening and saving

- `⌘O` opens the palette with one more ability: text that starts with `~`, `/` or `.` is a path, and the rows show what is in that folder. `Tab` completes, and `Enter` opens a file or goes into a folder. Until a path is typed, the list shows the recent files. Only Markdown files are listed, but any file can be opened by its full name.
- The system open panel is one step away, for places that are easier to find by eye: choose the last row or press `⌘O` again.
- A file dropped on the palette opens, and the palette goes away. The palette stays open while another app is in front, because that is where the file is dragged from.
- Any file can still be dropped on the window or named in the terminal, because then the reader is asking for exactly that file. A dropped file opens in a tab; it is never pasted as a path. Plain text and code stay as they are: read as Markdown, their `#` would turn into headings and their indents into code. Code is colored based on the file extension. A picture is shown whole and never larger than its actual size. For anything else, the page says that the file is binary and gives its kind and size instead of an error, so the reader learns what the file is. Pictures and binary files cannot be edited or saved, and none of these files creates a project.
- `mdv` hands the file to the app and returns at once, so the terminal stays free and gets no messages. The file opens in a tab of the running app, like one from Finder.
- Started without a file, the app shows an empty page with the palette for opening, or the windows and tabs from last time if the settings say so. Restoring them is off by default: a viewer should start with what was asked for. `Esc` closes the palette and leaves the empty page to write on, and so does `⌘N`.
- Saving is explicit. This is a viewer first, and a stray keypress must not change a file.
- Every tab keeps its own unsaved text, caret, page position and undo history. A dot marks unsaved text in the tab and the sidebar. Undoing back to the saved text removes the dot.
- Closing a tab with unsaved text asks about it, closing a window asks about each of its files, and quitting asks about the files in all windows. The app quits when its last window closes.
- A file created with `⌘N` asks for a location only on the first save. Closing it while it is empty asks nothing. The location is a path in the same palette, with the name selected and recent folders below. A folder is never created there: a typo would make one.
- `⌘R` renames the file in place, with the name selected and the extension pale, because it rarely changes. A name typed without an extension keeps the old one. A name that is already taken is refused, and the existing file is never replaced. Tabs, history and undo stay, and unsaved text stays unsaved.
- A path that does not exist opens an empty page. The file appears only when it is saved.
- When another program changes the open file, the page updates in place. If there are unsaved edits, the app asks, once per change, when the file is on screen. Reloading is the default, because `⌘Z` brings the replaced text back. Saving over someone else's change also asks, and there the default is to cancel: nothing could bring that version back.
- A deleted file stays open and counts as unsaved, because the only copy is in memory. Opening a listed file that is gone shows an error, not an empty page.

## Out of scope

Export, Mermaid, math, plugins, a settings window (the “settings” are just a file; see `docs/settings.md`).
