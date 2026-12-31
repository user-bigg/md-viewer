# MD Viewer

A small Markdown viewer and editor for the Mac. Open a file, read it, fix a line, close it.

![Editing in place, file search, dark theme and comparing versions of a file](docs/assets/demo.gif)

My agents write plans, notes and reports in `.md`, and I'm the one who has to read them. My code editor is usually open anyway, but there I'm looking at raw markup. Here I see the actual text, and I can fix it on the spot. For big edits, a code editor is still better. For reading, flipping through nearby files and fixing a couple of lines, I'd rather use this.

- Text is always formatted. You only see the asterisks and pound signs where your cursor is.
- `⌘B` shows the other files in the folder. Arrow keys flip through them.
- `⌘P` finds a file by name, and `⇧⌘F` searches the text of all of them.
- `⇧⌘,` steps back through older versions if the file is in git. `Enter` puts the old version next to the current one and shows what changed, down to the word.
- If a file changes on disk, the page updates by itself.
- Light and dark themes.

Built with Rust and AppKit. No Electron, no browser inside. It's 2.3 MB, never goes online and, by default, doesn't keep track of what you open.

## Install

There's no prebuilt app, so you build it yourself. If you have a coding agent, give it this:

> Clone https://github.com/user-bigg/md-viewer, check what `bundle/build.sh` does, then build and install MD Viewer by following the README.

Or do it by hand. You need macOS 14 or later, [Rust](https://rustup.rs) and the Command Line Tools (`xcode-select --install`).

```sh
git clone https://github.com/user-bigg/md-viewer
cd md-viewer
bundle/build.sh
ditto "target/MD Viewer.app" "/Applications/MD Viewer.app"
```

To open files from the terminal with `mdv`:

```sh
mkdir -p ~/.local/bin
ln -s "/Applications/MD Viewer.app/Contents/MacOS/mdv" ~/.local/bin/mdv
mdv README.md
```

Make sure `~/.local/bin` is in your `PATH`.

There are no automatic updates. To get a new version, run `git pull` and build again.

## Keys

| Keys | What they do |
|---|---|
| `⌘P` | go to a file |
| `⇧⌘F` | search all files |
| `⌘F` | find on the page |
| `⌘B` | sidebar |
| `⌘S` | save |
| `⌘E` | reading mode, no accidental edits |
| `⇧⌘,` and `⇧⌘.` | older and newer version |
| `Enter` in an older version | compare it with the file, `↑` `↓` jump between changes |
| `⌘[` and `⌘]` | back and forward |
| `⌘`-click a tab | open it side by side |
| Hold `⌘` at the top of the page | a ruler for the text width |

`⌘,` opens the settings. They're Markdown too: `~/.config/md-viewer/settings.md`.

## What's missing

Export, math, Mermaid and plugins.

## License

[MIT](LICENSE). Do whatever you want with it.
