# Design

The window is the document. No toolbar, status bar or mode switches. Tabs are the only thing beside the text, and only when several files are open. Everything else appears on a shortcut, at once and without animation, and goes away.

## Editing in place

- Text is always formatted. Inline markers (`**`, `` ` ``, `[]()`) are hidden. When the caret enters a formatted span, only that span shows its markers, in a pale color. The backslash of an escaped character, such as `\*` or `\|`, is a marker too.
- Every heading shows a single pale `#`, whatever its level; the text size tells the level. The other `#` characters appear only while the caret is in the heading, so the level stays editable. A heading underlined with `=` or `-` has no `#` in the file, so it shows none, but a thin line across the column in place of these characters.
- The `#` hangs in the left margin, so heading text lines up with the body and never shifts. In a quote or a list it stands before the text.
- A click on a bullet, a number, a quote bar or in the margin puts the caret at the start of the text in that line, and dragging starts there too. The raw marker stays hidden, because the reader aims at the line, not at characters that are not on screen. `←` from the start of the text goes into the marker; while the caret is there, clicks reach it as well. A click between two lines goes to the nearest one.
- Selecting text never reveals or hides markers: text must not move under the pointer. Copying gives the Markdown source. The selection covers the text column, not the margins. In code it stays inside the card, in a table inside the grid.
- Code blocks show their full source while the caret is inside.
- Tables are edited in place: cells are ordinary text, and the pipes stay hidden. The source never shows, whether the table is narrow or wide, and the grid does not move when the caret enters. A click on the empty part of a cell puts the caret into that cell, not into the closest text. A click below a table that ends the file goes to the empty last line, and text typed there starts a paragraph instead of a new row.
- A file opens for reading: at the top, without a caret, and arrow keys scroll. Clicking the text places the caret and starts editing. Clicking a checkbox only toggles it, and clicking an image does nothing.

- `⌘E` turns the tab into a page for reading, with a small lock beside its name: no caret and no accidental edits, not even undo or checkboxes. Text can be selected and copied, and a plain click opens a link, because it cannot mean anything else there. Every tab has its own mode.

Editing keys are described in `docs/keys.md`.

## Typography

Spacing shows structure: the distance inside an element is always smaller than the distance around it. Lines are closer than list items, items closer than paragraphs, paragraphs closer than sections.

| Element | Size / line height, pt |
|---|---|
| Body, lists, quotes | 16 / 24, system font |
| Heading 1 | 28 / 36 semibold |
| Heading 2 | 22 / 28 semibold |
| Heading 3 | 18 / 24 semibold |
| Headings 4 to 6 | 16 / 24 semibold; 5 and 6 are gray |
| Code block | 14 / 20 monospaced |
| Inline code | 0.875 of the surrounding text |

| Distance | pt |
|---|---|
| Between list items | 6 |
| Between paragraphs | 12 |
| Above a heading | 36 |
| Below a heading | 12 |
| Window edge to text, top | 48 |

- The column is centered and at most 640 pt wide, unless the reader sets another width: about 75 characters of Cyrillic or 88 of Latin text. Side margins are at least 80 pt, which leaves room for hanging markers. They shrink to 28 pt when the column would be narrower than 320 pt.
- One left edge. Heading `#`, bullets, numbers and checkboxes hang in the margin, and text lines up with text. Wrapped lines start under the text, not under the marker. Each nested list level moves 24 pt to the right, a quote 20 pt.
- Several blank lines in the source stay several: the viewer never hides the structure of the file. Quotes, dashes and spaces stay as typed.

## Window and text size

The line at the top edge stays in place while the window changes size, and returns exactly when the window gets its old width back. Text wraps to the new width at every step, so nothing changes when the mouse button is released. The window never shows blank areas. The knob of the scroller moves only when the page does: a click or a typed letter leaves it alone. An image moves only when the text above it wraps differently.

The window opens with the size and at the place it had last time. Both live in the system preferences, not in a file of our own; the system also brings the window back when its screen is gone.

`⌘+` scales the whole page: text, images, spacing and the column, which then wraps to the window. Proportions stay the same at every size. The size is remembered in the same preferences. `⌘=` works like `⌘+`, without `⇧`. The sidebar and the palette keep the system size.

Point at the top of a page and hold `⌘`, and a ruler hangs from the edge of the window. Drag anywhere along it to make the column wider or narrower.

- It counts characters, not points: the length of a line is what makes reading easy or hard, and it stays the same at every text size. The number comes from the letters of the open document.
- The strokes stand still and the edges move, as on a real ruler. Strokes outside the column fade away, so the eye goes to the edges. While dragging, two lines run down from them and show where the text will end.
- Two dots mark the usual width. The edges stick to it, and a double click brings it back. Pulled to the side of the window, the column fills it and follows it.
- `⌘` belongs to shortcuts first. The ruler shows only while the pointer is in the empty margin at the top, after a moment, and any other key sends it away. Without the pointer there, every `⌘1` would make it jump.
- The width is kept in the system preferences next to the text size.

## Tabs

- The title bar has the color of the page, so the window is one sheet. The tabs stand in it as plain words, all in one weight: a bold tab would be louder than the page. Only tabs whose pages are on screen lie on a gray plate, because with several pages side by side the shade of the words alone does not tell which are open. The plate of the current tab is about twice as strong as the others, and all of them fade a little when another window is in front. The name of the current tab is pure white or black, so that it stays crisp on its plate. The plates are gray, not the accent color, which belongs to links and selected text. Between them hangs a thin stroke that fades at both ends, a relative of the ruler: it tells where the folder of one tab ends and the name of the next begins. A single file is just a title.
- A hidden character in a file name shows as `�` everywhere, and a line break as a space, so that one name cannot look like another or stretch a message off the screen.
- Files with the same name show the first folder that tells them apart. A dot marks unsaved text, and turns into a pale cross under the pointer. The place for it is always kept, so nothing moves.
- Browsing must not leave a trail of tabs. A file chosen in the sidebar, in the palette or by a link opens in a temporary tab, in italics, and the next one takes its place. An edit or a double click, on the tab or in the sidebar, keeps it. A file opened on purpose, from Finder or with `⌘O`, stays at once.
- New tabs go to the end, in the order of opening. A tab moves by dragging, and the others make room for it; the window moves by the empty part of the bar. A tab that was moved stays, like one that was edited.
- `⌘` with a click on a tab, or on a file in the sidebar, shows its page beside the current one; the same click on a tab takes it away, and a plain click shows one page again. There is no fixed number of pages: as many as fit at 320 pt, about 40 characters a line. In a narrower window the rest wait and come back when it grows; the current page always shows. Commands go to the page that was clicked last, the one with the strongest plate.
- Under the pointer a tab gets a fainter plate that glides from tab to tab. This, dragging and the strip of versions are the only motion that follows the hand: they can be caught halfway, and are off when the system asks for less motion.
- Closing a tab returns to the one used before it, not to its neighbor. `⇧⌘T` brings a closed tab back to its old place.
- `⌘[` and `⌘]` walk through the visited files, because links lead from one document to another. A file comes back at the line where it was left. A link to a heading is a step too: `⌘[` returns to the line with the link, and pages beside stay open.
- Tabs shrink when they do not fit, down to a width that keeps their names apart. Then the row scrolls, with two fingers or the wheel. An arrow stands at each edge that hides more tabs, and only there; it turns the row by most of its width. The tabs fade under the edge, so a cut name reads as a row that goes on. Looking around opens nothing; the row returns to the current tab when another one is chosen.

## History

- `⇧⌘,` and `⇧⌘.`, the keys with `<` and `>`, walk through the versions of the file in git. The old text covers the page and can only be read; the page itself, with unsaved text and caret, waits below. `Esc` returns to it, and so do choosing a tab and opening the palette.
- The strip at the bottom has a stroke for every commit, a relative of the ruler: width is measured at the top, time at the bottom. A click or a drag along it chooses a version, and so do `←` and `→`. The strokes answer to clicks 10 pt around them, with the hand pointer; the rest of the strip does nothing, so a click into the empty space does not jump to the last version. Many versions stand closer together, and when they do not fit, the ends fade. The tall stroke flows to the chosen version like a wave through the strokes between, at the pace of the tabs, so the eye sees the direction and the distance. The page and the caption change at once: waiting for the motion would slow down reading.
- The strip, the date and the message start at the left edge of the text and never move, so the eye can stay on them while versions go by. The message is the first line of the commit; the rest shows under the pointer. The last stroke is the file as it is now.
- A bar in the margin marks paragraphs that changed in the version, and a short stroke a place where text was only removed. A full comparison would turn reading into reviewing. The color is a marsh green, the only one in the app: it must not be taken for a link or a found word. The first version has no marks, because everything in it is new.
- Going to another version keeps the paragraph at the top of the page. If no change is in sight, the page goes to the nearest one. Only the present stays where the reader left it.
- A file unknown to git has no history, and the keys do nothing.

## Elements

- The caret is as tall as the letters, from ascender to descender, and sits on the baseline: 19 pt in body text. It never takes the line height, so it stays the same next to wrapped lines, list items and blank lines. It changes only with the font: taller in headings, shorter in code.
- Code blocks sit on a soft card with 8 pt corners and 16 pt padding; indented code has 12 pt above and below. The fences live inside that padding, so revealing them does not move the code.
- Code with a known language after the fence is colored: words of the language, strings, numbers, types, calls, keys, comments, and added and removed lines of a diff. Punctuation and names stay plain, so the colors show structure. Unknown languages and blocks without a language stay plain: guessing would often be wrong. The palette is that of GitHub, because readers of Markdown know it and it is readable on both backgrounds.
- Inline code has a rounded background with 3 pt side padding.
- The mouse pointer is an arrow over checkboxes and images, because a click there does not place the caret. Over a link it is a hand while `⌘` is held. Elsewhere it is the text cursor.
- Quotes have a thin 2 pt gray bar that runs without breaks through the whole quote. It starts level with the letters, not with the line box. A nested quote adds its own bar. In a list item the bar stands between the marker and the text, because the quote is inside the item. While the caret is in the marker, each `>` stands next to its bar, and the text does not move.
- Tables have no frame: a line under the header and thin lines between rows. Columns are as wide as their text, 28 pt apart, and the first one lines up with the body. If the table does not fit, text wraps inside its cells.
- Hidden characters show as a small badge with a yellow warning sign and a code: `\0`, `\x07`, `U+200B`. A file must not hide anything from its reader. Resting the pointer on a badge says “Invisible character”, the same for all of them: the code on the badge is enough for those who want to know more. This covers control characters, zero-width characters and text direction overrides, which lose their effect on screen. Tabs, no-break spaces and joined emoji are ordinary text.
- Links have a thin line under the text, at 40 % of the link color, with gaps around descenders. The line marks a link without relying on color alone and stays quieter than the text. It is always there: nothing changes on hover except the pointer.
- `⌘` with a click opens a link; a plain click only places the caret, except in reading mode. `http`, `https` and `mailto` links open in the default app, links to Markdown files in a tab, and links to headings, `#usage` or `guide.md#usage`, scroll to them. Headings are named as on GitHub, because that is where such links are written; `<a id>` works too. Nothing else opens: a document must not start apps or open other local files with a click. Bare `http://` and `https://` addresses are links too.
- An image is drawn when it stands alone in a one-line paragraph. Inside a sentence it shows its description, in italics. A missing or remote image does the same, and so does one that could freeze the page: over 268 million pixels, or an SVG that copies its own parts more than 100,000 times; the viewer never goes online. Images may live outside the folder of the document, because `../assets` is common. Files not downloaded from iCloud count as remote, and so do network volumes, except the one the document is on.
- Images fit the column, up to 420 pt high. One click does nothing, so the page never jumps. A double click shows its source above it, with the caret in it. The page scrolls only if that line would be off screen, and leaves 24 pt above it. Resting the pointer on an image shows its description.
- GIFs play, because a frozen demo tells nothing. When the system asks for less motion, they stand still.
- Colors come from the system and follow its appearance, unless the settings choose light or dark. Four exceptions: the sidebar and the palette are plain grays, each a step away from the page, because the system tints its own materials with the wallpaper and the page is neutral; code has its own palette, links on dark are lighter and softer, because the system blue is too saturated there, and found text has its own colors. The accent and link colors are only for checked boxes and links. The matching letters in the palette stand out by strength, like the current tab.
- Found text has a translucent yellow background with rounded corners, as tall as the letters. The current match is stronger than the rest. On dark it is violet: a translucent yellow turns brown or olive there. The page is never dimmed. An edit clears the highlight until the next search.

## Files

- `⇧⌘N` opens another window, with tabs, projects and a sidebar of its own, a little below the first one. It starts with an empty page in the same folder, and the first opened file takes its place. The text size and the column width are the same in all windows. A file opened from Finder comes up in the window that already has it. The same file may be open in two windows: a save in one reaches the other, like a change by any other program.
- The sidebar and the palette open files inside their window. The sidebar is closed by default and reaches the top of the window. `⌘B` toggles it and moves the keyboard there: arrow keys open files one after another.
- The folder of an open file is a project. A file outside the known projects adds its folder, and a folder leaves together with its last tab, so there is no list of projects to look after. It leaves after the time of a double click: rows must not move between two clicks. With several projects the sidebar puts the name of each above its files, and a click on the name folds them; a single one needs no name. A folder inside a repository is named with its parent, `site/docs`, because `docs` alone could belong to anything. The sidebar lists `.md`, `.markdown` and `.mdown` files without their extensions, and the folders that contain them. With no such files it stays empty.
- Hidden files, build caches, folders named `Library` and the code of others are left out: `node_modules`, `vendor`, `Pods` and the like bring hundreds of readmes nobody asked for. Names that people also give to their own folders, such as `packages`, `deps` or `env`, are left out only with a trace of a package manager. A file from such a folder, opened on purpose, counts as one from outside: its own folder joins as a project and leaves with it. Of the home folder, anything above it and the top folders of the disk, only the top level is listed: walking it would take long and bring up permission requests. The list stops at 20,000 files.
- The palette covers all projects and shows the folder next to the name. Until you type, it starts with the open tabs, of any kind, the previous one on top: `⌘P` and `Enter` switch between two files. Then it fuzzy-matches names and folders. Content search uses the same palette and opens the file at the match. It also sees unsaved text. It skips files not downloaded from iCloud, because reading them would download them. It shows up to 20 matches of a file and 200 in all.
- The palette takes at most the upper half of the window, with 3 to 9 rows, and the lower half belongs to the text. The page is never pushed down to make room: the gap changed with the number of rows, so the page jumped while typing. A page chosen by name stands as it will after `Enter`. A found line that is already in sight below the palette moves nothing; any other is scrolled to two thirds of the page, always the same place, so the eye can wait there. `Enter` does not move the page.
- Near the beginning of a file there is nothing to scroll, and the palette may cover the found word. The word then shows through the palette in its own place for a second and fades, which tells where it is without moving anything. When the system asks for less motion, it goes without fading.
- The page shows the selected file at once, `Enter` opens it, and `Esc` brings back the old page as it was, with its caret. Opening the palette alone changes nothing. Of a large file only the beginning is shown, because the preview must keep up with the arrow keys; files not downloaded from iCloud have none. A click on the shown page opens it.
- A capital letter in the query makes both searches match case.
- The selected row is gray, not the accent color, so the list stays quieter than the page.

## Shortcuts

Keep this list short. A new shortcut needs a strong reason. These are the usual ones; the settings can change them, see `docs/settings.md`.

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
| `⌘,` | settings, and close them |

`⌘B` belongs to the sidebar, so there is no shortcut for bold. Other standard keys, such as `⌘Z`, `⌘W` for a tab, `⇧⌘W` for the window and `⌘1` to `⌘9` for tabs, work as everywhere and are not listed.

## Questions

- A question looks like the palette and stands in the same place, so the eye knows where to look. `←` `→` and `Tab` move, `Enter` answers, `Esc` takes the answer that changes nothing.
- The usual answer is on the right and chosen from the start. It may replace text only if `⌘Z` brings it back; otherwise the safe answer is chosen.
- A question that comes by itself, such as a change on disk, can meet a hand that is typing. It ignores letters and `Enter` until the typing stops for a moment.

## Opening and saving

- `⌘O` opens the palette with one more ability: a text that starts with `~`, `/` or `.` is a path, and the rows show what is in that folder. `Tab` completes, `Enter` opens, and on a folder it goes inside. Before that the list holds the recent files. Only Markdown files are listed, but any file opens by its full name.
- The system panel stays one step away, for a place that is easier to find by eye: the last row, or `⌘O` again.
- A file dropped on the palette opens, and the palette goes away. It stays while another app is in front, because the file is dragged from there.
- Any file can still be dropped on the window or named in the terminal, because then the reader asks for exactly this one. A dropped file opens in a tab; it is never pasted as a path. Plain text and code stay as they are: read as Markdown, their `#` would turn into headings and their indents into code. Code gets its colors by the extension. A picture is shown whole and never larger than it is. Anything else says that it is binary, with its kind and size, instead of an error: the reader learns what the file is. Pictures and binary files cannot be edited or saved, and none of these files makes a project.
- `mdv` gives the file to the app and returns at once, so the terminal stays free and gets no messages. The file opens in a tab of the running app, like one from Finder.
- Started without a file, the app shows an empty page with the palette for opening, or the windows and tabs of the last time if the settings say so. This is off by default: a viewer should start with what was asked for. `Esc` leaves the empty page to write on, and so does `⌘N`.
- Saving is explicit. This is a viewer first, and a stray key press must not change a file.
- Every tab keeps its own unsaved text, caret, page position and undo history. A dot marks unsaved text in the tab and the sidebar. Undoing back to the saved text removes the dot.
- Closing a tab with unsaved text asks about it; closing a window asks about each of its files, quitting about the files of all windows. The app ends with its last window.
- `⌘N` asks for a place only on the first save. Closing it while it is empty asks nothing. The place is a path in the same palette, with the name selected and recent folders below. A folder is never created there: a typing mistake would make one.
- `⌘R` renames the file in place, with the name selected and the extension pale, because it rarely changes. A name without an extension keeps the old one. A taken name is refused, never replaced. Tabs, history and undo stay, and unsaved text stays unsaved.
- A path that does not exist opens an empty page. The file appears only when it is saved.
- When another program changes the open file, the page updates in place. With unsaved edits the app asks, once per change, when the file is on screen. Reloading is the default, because `⌘Z` brings the replaced text back. Saving over someone else's change also asks, and there the default is to cancel: nothing could bring that version back.
- A deleted file stays open and counts as unsaved, because the only copy is in memory. A listed file that is gone shows an error, not an empty page.

## Out of scope

Export, Mermaid, math, plugins, a settings window (the “settings” are just a file, see `docs/settings.md`).
