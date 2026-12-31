# Settings

The settings are a Markdown file, `~/.config/md-viewer/settings.md`, and the app itself is the window for editing it. The people who use this app work with AI agents, and an agent can change a text file. A settings window would need code and a design of its own; a document with checkboxes and a table already has both.

## What belongs there

- Only what a person chooses: the theme, the shortcuts, whether the last tabs come back and whether recent files are remembered. The size of the text and the place of the window stay in the system preferences, because the app changes them by itself, and a file that changes by itself is hard to edit and to share.
- Before adding a setting, try to find the answer in the document or the system. The indent of code, for example, comes from the code.

## Opening and applying

- `⌘,` opens the page in a tab and closes it when pressed again. The sidebar keeps its folder: this is a side trip, not a new project. With nothing to go back to, the app asks for a file.
- The page is a form, not a text to edit: people should not type `⌘` or care about backticks. A click on a checkbox chooses, a click on a shortcut waits for the new keys, `⌫` turns it off and `Esc` leaves it. A round arrow beside a changed shortcut brings back the usual one; it shows only there, because elsewhere it has nothing to do.
- There is no undo here: a click changes a setting, and another click changes it back. If a save fails, the page returns to the values that are in force.
- While the page waits for keys, the shortcut shows its backticks and a caret, like any code that is being edited. The text beside it says what to press, or why a key was refused: the answer belongs where the eyes are, not in the title of the window.
- Every change is saved and applied at once, in every running copy of the app, and also when another program changes the file. Without a file, the page shows the usual values, and looking at them creates nothing. A file with only a few lines is shown with the missing ones.
- The themes are a choice of one, so checking one clears the others. Any other checkbox, in this file too, is independent.
- `View → Appearance` writes to the same file. Two places to keep a theme would disagree one day.

## Recent files

- Names of files say a lot about a person, so nothing about them is written down unless the reader asks. By default the recent files live in memory and end with the app. Turning the setting off erases the list at once, and also the last folder of the system open panel, which macOS writes by itself.
- A settings file that cannot be recognized erases nothing: it may have said to keep the list.
- “Reopen last tabs” writes the open files down as well, but that is what it is for.

## The default app

- While another app opens Markdown files, the page has a button for changing that, above the first section. It looks like a link and is ordinary Markdown, so it wraps and takes its place like any other text. Without a section there is no button.
- The button is never in the file. macOS remembers the default app and can change it without us, so a line in the file would soon be wrong, and a copied file must not choose an app on another Mac. The line is added when the page is shown and taken out when it is saved.
- It is there only while it has something to do. A click does not remove it: macOS may ask for a confirmation, and only its answer counts. The app looks again when it comes to the front.
- The same link in any other document does nothing: a document must not change the system.
- The app never asks by itself, not even once. People who want this look in the settings.

## Reading

- The file is read line by line, and every line stands alone: a checkbox with the name of a theme or with “Reopen last tabs” or “Remember recent files”, a table row with the name of an action. Order, headings and other text do not matter, so people may add notes, and one mistake does not cost the rest. Lines inside a closed code block are examples and do not count.
- A shortcut needs `⌘` or `⌃`, otherwise it would take a letter away from typing. Function keys may stand alone. Shortcuts that every Mac app shares, such as `⌘C` and `⌘W`, and the numbers of tabs cannot be taken.
- An action keeps its usual shortcut when its line is missing or wrong. If another action took that shortcut, it stays without one. Mistakes made in the file by hand are explained while the page is open.
- A file that cannot be recognized at all, for example half written by another program, changes nothing while the app runs.

## A damaged file

- A file that is not valid text opens as a repaired page: what could be read, and the usual values for the rest. The file on disk stays as it is until the first change.
- That change first copies the damaged file to `settings.broken.md`, or to the next free name. Repairing must never be the reason why settings are lost. It is a copy, not a move, because the file may be a link into a folder with dotfiles.
