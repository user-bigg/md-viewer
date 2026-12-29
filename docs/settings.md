# Settings

The settings are a Markdown file, `~/.config/md-viewer/settings.md`, and the app itself is the window for editing it. The people who use this app work with AI agents, and an agent can change a text file. A settings window would need code and a design of its own; a document with checkboxes and a table already has both.

## What belongs there

- Only what a person chooses: the theme and the shortcuts. The size of the text and the place of the window stay in the system preferences, because the app changes them by itself, and a file that changes by itself is hard to edit and to share.
- Before adding a setting, try to find the answer in the document or the system. The indent of code, for example, comes from the code.

## Opening and applying

- `⌘,` opens the file in the same window and goes back when pressed again. The sidebar keeps its folder: this is a side trip, not a new project. With nothing to go back to, the app asks for a file.
- Nothing is written until `⌘S`. Without a file, the page shows the usual values, and looking at them creates nothing.
- Saving applies the file at once, in every running copy of the app and also when another program changes it.
- The themes are a choice of one, so checking one clears the others. Any other checkbox, in this file too, is independent.
- `View → Appearance` writes to the same file. Two places to keep a theme would disagree one day. It changes only the theme: other edits on the open page still wait for `⌘S`.

## Reading

- The file is read line by line, and every line stands alone: a checkbox with the name of a theme, a table row with the name of an action. Order, headings and other text do not matter, so people may add notes, and one mistake does not cost the rest. Lines inside a closed code block are examples and do not count.
- A shortcut needs `⌘` or `⌃`, otherwise it would take a letter away from typing. Function keys may stand alone. Shortcuts that every Mac app shares, such as `⌘C` and `⌘W`, cannot be taken.
- An action keeps its usual shortcut when its line is missing or wrong. If another action took that shortcut, it stays without one. Mistakes are explained after saving, while the file is open.
- A file that cannot be recognized at all, for example half written by another program, changes nothing while the app runs.

## A damaged file

- A file that is not valid text opens as a repaired page: what could be read, and the usual values for the rest. The file on disk stays as it is until `⌘S`.
- Saving first copies the damaged file to `settings.broken.md`, or to the next free name. Repairing must never be the reason why settings are lost. It is a copy, not a move, because the file may be a link into a folder with dotfiles.
