# Design

The window is the document. No toolbar, tabs or mode switches. Everything else appears on a shortcut and goes away.

## Editing in place

- Text is always formatted. Inline markers (`**`, `` ` ``, `[]()`) are hidden.
- When the caret enters a formatted span, only that span shows its markers, in a pale color.
- Every heading shows a single pale `#`, whatever its level; the text size tells the level. The other `#` characters appear only while the caret is in the heading, so the level stays editable.
- The `#` hangs in the left margin, so heading text lines up with the body and never shifts.
- Code blocks and tables show their full source while the caret is inside.
- Clicking a checkbox toggles it. `⌘`-click opens a link.
- A file opens without a caret: reading comes first. Clicking the text starts editing.

## Look

| Element | Value |
|---|---|
| Body | system font 16 pt, line height 1.6 |
| Column | centered, up to 700 pt, margins at least 48 pt |
| Headings | 28 / 22 / 18 pt semibold, more space above than below |
| Code | SF Mono 14 pt, soft background, 8 pt corners |
| Colors | system colors, one accent for links, follows the system appearance |
| Motion | sidebar and palette only, up to 150 ms, respects Reduce Motion |

Headings sit closer to the text below so they read as part of their section.

## Files

- One window. The sidebar and the palette switch files inside it.
- The sidebar is closed by default. `⌘B` toggles it.
- The sidebar root is the folder of the opened file. It lists `.md` and `.markdown` files and the folders that contain them. With no such files it stays empty.
- The palette lists recent files until you type, then fuzzy-matches names. Content search uses the same palette and opens the file at the match.

## Shortcuts

Keep this list short. A new shortcut needs a strong reason.

| Keys | Action |
|---|---|
| `⌘O` | open a file or folder |
| `⌘P` | go to file |
| `⇧⌘F` | search in all files |
| `⌘F` | find in document |
| `⌘B` | toggle the sidebar |
| `⌘S` | save |
| `⌘+` / `⌘−` | text size |

`⌘B` belongs to the sidebar, so there is no shortcut for bold.

## Saving

- Saving is explicit. This is a viewer first, and a stray key press must not change a file.
- Unsaved text stays in memory when you switch files. A dot marks it in the title and the sidebar.
- Quitting with unsaved text asks first.

## Out of scope

Tabs, export, Mermaid, math, plugins, a settings window, syntax highlighting in code blocks.
