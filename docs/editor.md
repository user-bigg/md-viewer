# Editor

## Hiding markers

Markers stay in the text and are hidden with attributes only: a near-zero font size and a clear color. As a result, copy, find and undo work on the real source.

Styling must never change characters. That would put formatting into the undo history and could corrupt the file.

## Code colors

- `core::highlight` is a small lexer with one table per language in `core::languages`. Off-the-shelf libraries need a regex engine or a C grammar per language, which is larger than the whole app. The cost is precision: the lexer knows words, strings and comments, not the grammar. When in doubt, leave the text plain: a missing color is better than a wrong one.
- The lexer reads code line by line and carries its state over, so an open comment or string continues onto the following lines. It runs with the parser on every edit and must stay linear: never scan to the end of the line for every character.
- Lines over 5,000 bytes stay plain. They are generated code, and thousands of attributes slow down layout.
- To add a language, add a table. Its names must be unique; a test checks this.

## Drawing

- Bullets, checkboxes, quote bars, cards and images are drawn by a custom `NSTextLayoutFragment`. Each source line carries its description in a text attribute, so drawing does not need to look anything up in the parsed document.
- Backgrounds must be translucent: the selection is painted under the text and would disappear behind an opaque fill.
- Do not center text with `NSBaselineOffsetAttributeName`: together with a fixed line height, it makes lines shorter. Place decorations relative to the baseline instead.
- Blank source lines are real lines in the text view. Most are 12 pt high and serve as the paragraph spacing; `docs/keys.md` tells which are taller.

## Caret

- AppKit draws the caret in its own `NSTextInsertionIndicator` subview and stretches it to the line height. `drawInsertionPoint` is not called on TextKit 2, and there is no public height setting.
- The editor corrects the frame after `updateInsertionPointStateAndRestartTimer` and `layout`. The correction must be idempotent. Check it on every new macOS version.
- The editor computes the caret position itself. AppKit does not move the caret while its line is off screen, so after a resize it shows up over other text; the editor moves it out of the way until its line is laid out. The selection affinity tells which side of a soft wrap the caret is on. Only in lines with right-to-left text does the editor keep AppKit's horizontal position.
- On a blank line with another one below, the caret sits where the first letter will appear. Between two paragraphs there is no room for that, and the caret would seem to be on the next line, so it starts at the top of the gap.
- AppKit puts the empty line at the end of a file too low when the line above is a 12 pt gap, and the first typed letter jumps up. The editor calculates the caret position from the line above. An empty file has no lines to measure, so there the position is a constant.
- In an empty list item only the hidden marker is left, and its tiny font puts the baseline at the bottom of the line. `letters_bottom` keeps the bullet and the caret where text would have them.
- Do not change text attributes on hover. It resets the mouse pointer, which then flickers.
- The empty line at the end of a file takes its height from the typing attributes, not from the text.
- Reading mode is a non-editable text view. A first responder check is not enough: the scroll view passes focus to the editor when the window opens.

## Selection and positions

- `Layout` subclasses `NSTextLayoutManager` because the system asks it for every selection rectangle and caret position. The system stretches a selection over the whole text container, far outside the page; the subclass clips each rectangle to the text of its line. This keeps the system colors, focus states and dragging.
- Badges and table columns are made with kerning after a character. Some macOS versions put the caret in the middle of the kerning, not after it, so the caret, clicks and highlights are off by half a badge. `Layout` measures the behavior of the running system once and corrects positions. Get positions from `layout::edge`, never from `locationForCharacterAtIndex`. Screen lines over 1,000 characters are left alone: only runs of hidden characters get that long, and measuring each position there takes minutes. Lines with right-to-left text are left to the system.
- Hidden list and quote markers have no width, so the system would place a click to the left of the text before the whole marker. `Layout` reports their caret positions far outside the page instead: clicks and drags then land at the start of the text, and arrow keys still step through every character. Do not drop these positions, or `←` could not enter a marker. This holds only for the mouse and plain `↑` and `↓`: a keyboard selection that starts inside a marker must keep its start, or deleting it corrupts the list. The system caches caret positions, so switching between the two flushes its cache.
- The system counts the space above a line as part of that line, and treats a click below the last line of a paragraph as a click at its end. `Navigation` moves the point to the nearest line first, for clicks and drags alike. Table rows keep their padding, because it belongs to the cell.

## Restyling

- Restyle only the lines whose look changed. A whole list is one block, so restyling by block makes typing slow in long lists.
- Comparing lines with the previous version is not enough to find what to restyle: a pasted copy of the line below looks unchanged. Lines touched by the edit are always restyled.
- An edit can change the blocks after it: an opening code fence affects everything up to its closing fence. Compare the parsed blocks, not only the edited line.
- Do not restyle while the text view has marked text. It breaks input method composition. A composition ends when the editor loses focus or the palette opens, and its text is styled at once.
- Undo changes the text without sending `textDidChange`, so the editor listens for the undo notifications. Selection callbacks can arrive in the middle of an edit, when it is not safe to change the storage: skip them while the parsed blocks are stale. The text storage delegate marks parsed blocks as stale; refresh them before using their ranges, or styling runs out of bounds.
- Loading text, or reloading it from disk, must clear the undo history. Otherwise undo applies edits from the previous text to the new one. A reload that replaces unsaved text is treated as an edit instead, so `⌘Z` brings that text back. Later reloads are edits too until the next save: agents write a file several times in a row, and the second write must not make the text unrecoverable.
- Restyling text above the screen moves the page: TextKit 2 replaces the exact heights of off-screen text with estimates. This happens when the caret leaves a heading that is scrolled away. Remember the line at the top edge before restyling, then scroll so that it stays in place and lay out the viewport again. Scroll offsets themselves may change; what matters is the position on screen.

## TextKit 2

- The text view must stay on TextKit 2, which lays out only the visible part of the document.
- Accessing `layoutManager` on the text view silently switches it to TextKit 1. Use `textLayoutManager`; if it is nil, the switch has happened.
- `textLineFragments` can be nil before layout, although the bindings declare it non-optional. Read it through `Fragment::lines`, or the app crashes.
- AppKit passes no range to `enumerateTextSegmentsInRange` when Writing Tools asks about a caret without a selection, although the headers promise one. `Layout` must accept that, or the app crashes while idle.
- AppKit guesses the heights of text it has not laid out, and can search for the text at a given height forever, taking gigabytes of memory. This happens when text above or below the window was cut by undo, a reload, or an input method that composes over a selection. There are two traps. A backward search with no starting point should start at the end of the text, as the documentation says, but finds nothing: `Content` passes the end instead. A search below the last line starts over from the first one: `content.rs` notices that it keeps going back, and the fragment then reports the end of the text as its own, which ends the loop.
- The estimated height of the whole page can change by half after a click, so the scroller knob must not follow it. `Gauge` holds a height for every line of the source, based on its kind and length. It does not have to be exact; it only has to stay the same until the text changes. `Bar` uses it in place of the system's values, and dragging the knob goes to the line at that fraction of the page.
- Do not look up the line for every rectangle of a selection: each lookup walks through the text, and a large selection took minutes. Off-screen rectangles are left as they are.
- `NSTextTable` also forces TextKit 1, so tables are built by hand (see below).
- Never edit the text storage or lay out the viewport inside a method that AppKit calls while it resizes the text view, such as `setFrameSize:` or `viewDidEndLiveResize`. AppKit keeps the viewport range across these calls without retaining it, and crashes when a new layout replaces it. The scroll view does this work after AppKit is done. In `viewDidEndLiveResize` the editor holds the range itself during the call to AppKit and restores the place after it.
- The text view draws on inner views that AppKit makes as tall as the page was at an earlier layout. When the page grows during a resize, the lines below their edge are cut off and the end of a long file looks blank. `stretch_layers` gives them the height of the page after every layout.
- Do not let the text container track the view's width. AppKit then keeps the old width while the window is dragged and wraps the text only on release. The scroll view sets the width at every step instead.
- To keep the page in place, lay out the line at the top edge, scroll to it, and only then lay out the viewport. In the other order, TextKit fills the screen around the old position, and everything below the top line lands in the wrong place at every other step. Test this on a short document: a long one hides it.
- Ask the clip view for the end of the page instead of computing it: the system adds room below the text for the window's rounded corners, and a page moved back by those 6 pt jumps under a click.
- When the top edge falls inside an image, the position is kept as a fraction of the image's height, because the image changes size with the column.
- Drawing reads the column width from the text container. Do not store it in attributes: restyling at every step makes resizing slow. Only images and tables that change size are restyled.
- In a narrow window the page is wider than the window and starts to the left of it, so only empty margin is cut off. The clip view blocks sideways scrolling. Do not use a negative container inset for this: TextKit 2 then draws nothing at all.
- With a vertical container inset, TextKit 2 stops drawing before the bottom of the window. The editor extends the viewport bounds by a margin in both directions. The margin also covers fast scrolling.

## Offsets

The parser counts UTF-8 bytes and AppKit counts UTF-16 units. They differ for any non-ASCII text. Convert parser offsets only in the offsets module, and test it with Cyrillic and emoji. Never slice a Rust string with an AppKit offset.

- Read text through `Editor::text`. The standard conversion returns an empty string for the whole document if it contains a single broken surrogate.
- Lines end with `\n`, `\r\n`, `\r` or U+2029, because AppKit starts a paragraph after each of them.
- For lists indented with tabs, `pulldown-cmark` reports an item from the end of the previous line. Skip to the marker first.
- Nesting deeper than 64 levels is ignored. Without a limit, a small hostile file freezes the app.

## Tables

- A row is one line of text. Hidden pipes get kerning that pushes the next cell to its column, so selection, undo and typing work as in any text.
- A paragraph cannot wrap in several columns, so when a table does not fit or has right-to-left text, the layout fragment draws its cells. Only the cell with the caret is live text: the paragraph indents squeeze it into its column, where it wraps by itself.
- In drawn cells the system knows nothing about letters or lines, so the editor tracks the mouse itself and the fragment draws the selection. A single click there never reaches AppKit. A double click first makes the cell live, then goes to AppKit, which selects the word.
- The caret can end up after the last hidden pipe, for example after a paste or `⌘→`. Move it into the cell before any key or typed text, or the edit breaks the row.
- Column widths depend on every row. After an edit, rows whose spacing changed are restyled, not only the edited one. The widths of cell text are cached.
- While the window or the ruler is dragged, only the tables near the visible area are updated at every step, and the rest once at the end. Otherwise a step took 0.4 s in a 5 MB file. A sudden change of width is applied to all of them at once.
- AppKit moves its whole array of attributes on every write, so a style and its kerning are written together, not one after the other.
- A tab character ignores kerning and shifts the columns, so rows show tabs as no-break spaces.
- `\|` is one character to the reader. An edit never leaves half of it: deleting one half deletes both, and text typed inside goes before it. A backslash that would end up before a border gets a space after it. `keep_pipes` watches this for every edit in a cell, because a single lost or added `|` moves all cells after it.
- For a table right after a checkbox, the parser does not report the checkbox. `markdown` finds it in the source; otherwise `[ ]` would become a cell.
- Spaces around the text of a cell are hidden, except next to the caret. Otherwise typing a space would throw the caret into the next column.

## Find

- The find bar is the system one, but the editor owns its own `NSTextFinder` instead of using the one inside `NSTextView`. This is the only way to turn off the dimming of the page and read the list of matches. The fragment draws the highlight.
- A match can sit in hidden text: a link address, a marker or a drawn table cell. The current match is treated like the caret, so its source is shown. The bar scrolls to a match before selecting it, so do not compare it with the selection.
- The system searches on another thread. Give it an immutable copy of the text, or an edit during the search crashes the app.
- The search starts from the selection. When the selection is off screen, a new search starts from the first visible line, so the page does not jump to the start. While the bar is open, the system continues from the previous match.
- `⌘G` must not move the focus out of the find field, or the next letter replaces the match in the document.
- The system gives matches only to an active app. Automated tests cannot see them; check highlighting in the running app.

## Hidden characters

AppKit gives control and zero-width characters no width, even with kerning. The `NSTextContentStorage` delegate replaces them with no-break spaces of the same length for display only. The stored text stays as it is.

Some of them, such as U+200D, form one character with the letter before them, and the system would delete both. Backspace removes only the badge, because the reader sees two things. Forward delete still removes both: the caret cannot stand between them, and after a partial deletion the next press would remove the character before.

Hints for badges and images are system tooltips. Their areas must exist before the pointer arrives: the system does not notice a pointer that is already inside a new area. So everything on screen that has a hint gets its area shortly after every restyle, scroll and resize.

## Comparison

Words are compared only inside the lines that differ, and the result is computed again in the background after an edit. A page tells the other one about its scrolling from `reflectScrolledClipView:`, and the page that follows must not answer. It does not follow while the window is being resized, when laying out text is not safe.

## Images

Read the size from the file header and decode a thumbnail when the image is drawn: large enough for the widest column on a Retina screen, so resizing does not decode it again. When the page is zoomed in, the image is decoded again with as many pixels as the zoom needs, but never more than the file has. Do not use `NSImage` for this, because it decodes the full picture: a 1 MB file can take 1 GB of memory. Decoded images share a 64 MB cache. SVG and PDF files have no such header, so they do go through `NSImage`, up to 5 MB. They are kept as the pixels they take up on screen, 8 bytes each. A closed page empties its cache itself, because AppKit may hold its text attributes, and with them the pictures, for much longer.

GIFs are played by the `gif` crate, one frame at a time. ImageIO could do it without a dependency, but it decodes about 30 frames ahead and keeps them, which takes 130 MB for a demo in a readme, and it may decode them again while drawing, which takes 300 ms on the main thread. Animated PNG and WebP files are rare and stay still.

Frames are prepared in the background, one ahead; a late frame leaves the old one on screen. A frame goes into the same cache and is drawn by the same fragment as a still picture: a view on top would lag behind the text while typing. Frames are not downscaled, so a GIF over 16 million pixels stays still. Playback stops when the image, the page or the window is out of sight, because an idle app must do nothing. It resumes from the same frame: the last four decoders are kept, because a frame holds only what changed since the one before. Playback starts and stops a little beyond the edge of the window, even while scrolling, so the reader never sees a frozen picture scroll into view.
