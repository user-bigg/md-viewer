# Settings

The settings are a Markdown file, `~/.config/md-viewer/settings.md`, and the app itself is the window for editing it. The people who use this app work with AI agents, and an agent can edit a text file. A settings window would need its own code and design; a document with checkboxes and a table already has both.

## What belongs there

- Only what a person chooses: the theme, the shortcuts, whether the last tabs come back and whether recent files are remembered. The text size and the window position stay in the system preferences, because the app changes them on its own, and a file that changes on its own is hard to edit and to share.
- Before adding a setting, try to find the answer in the document or the system. Code indentation, for example, comes from the code.

## Opening and applying

- `⌘,` opens the page in a tab and closes it when pressed again. The sidebar keeps its folder: this is a side trip, not a new project. If there is nothing to go back to, the app asks for a file.
- The page is a form, not text to edit: people should not have to type `⌘` or care about backticks. Clicking a checkbox selects it. Clicking a shortcut waits for the new keys; `⌫` turns the shortcut off and `Esc` leaves it as it was. A round arrow beside a changed shortcut restores the default; it shows only there, because elsewhere it has nothing to do.
- There is no undo here: a click changes a setting, and another click changes it back. If a save fails, the page goes back to the values in effect.
- While the page waits for keys, the shortcut shows its backticks and a caret, like any code that is being edited. The text beside it says what to press, or why a key was refused: the answer belongs where the reader is looking, not in the window title.
- Every change is saved and applied at once, in every running copy of the app, and also when another program changes the file. Without a file, the page shows the defaults, and looking at them creates nothing. If a file has only a few lines, the page shows the missing ones too.
- Only one theme can be chosen, so checking one clears the others. Every other checkbox, in this file too, is independent.
- `View → Appearance` writes to the same file. If the theme were kept in two places, they would disagree one day.

## Recent files

- File names say a lot about a person, so none of them are written down unless the reader asks. By default the recent files live in memory and are gone when the app quits. Turning the setting off immediately erases the list, along with the last folder used in the system open panel, which macOS saves on its own.
- A settings file that cannot be recognized erases nothing: it may have said to keep the list.
- “Reopen last tabs” also writes down the open files, but that is what it is for.

## The default app

- While another app opens Markdown files, the page has a button for changing that, above the first section. It looks like a link and is ordinary Markdown, so it wraps and flows like any other text. If there are no sections, there is no button.
- The button is never in the file. macOS remembers the default app and can change it without us, so a line in the file would soon be wrong, and a copied file must not choose an app on another Mac. The line is added when the page is shown and removed when it is saved.
- It is there only while it has something to do. A click does not remove it: macOS may ask for confirmation, and only that answer counts. The app checks again when it comes to the front.
- The same link in any other document does nothing: a document must not change the system.
- The app never brings this up on its own, not even once. People who want it will look in the settings.

## Reading

- The file is read line by line, and every line stands alone: a checkbox with the name of a theme or with “Reopen last tabs” or “Remember recent files”, or a table row with the name of an action. Order, headings and other text do not matter, so people can add notes, and one mistake does not ruin the rest. Lines inside a closed code block are examples and do not count.
- A shortcut needs `⌘` or `⌃`; otherwise it would take a letter away from typing. Function keys can be used alone. Shortcuts that every Mac app shares, such as `⌘C` and `⌘W`, and the tab numbers cannot be reassigned.
- An action keeps its default shortcut when its line is missing or wrong. If another action has taken that shortcut, it is left without one. Mistakes made by editing the file by hand are explained while the page is open.
- A file that cannot be recognized at all, for example one half written by another program, changes nothing while the app is running.

## A damaged file

- A file that is not valid text opens as a repaired page: whatever could be read, and the defaults for the rest. The file on disk stays as it is until the first change.
- That change first copies the damaged file to `settings.broken.md`, or to the next free name. A repair must never be the reason settings are lost. It is a copy, not a move, because the file may be a link into a dotfiles folder.
