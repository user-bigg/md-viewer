# MD Viewer

Fast, minimal Markdown viewer for macOS with in-place editing. Rust + AppKit.
The app is named "MD Viewer", the package `md-viewer`, the command `mdv`.

## Commands

```sh
cargo run -- docs/example.md
cargo test --workspace
cargo test --test editor -- ruler     # one scenario; also for files, browser, panels
bundle/build.sh                       # target/MD Viewer.app
cargo clippy --workspace --all-targets -- -D warnings
git config core.hooksPath .githooks   # once per clone
```

## Rules

- Everything in the repository is in English, except sample text that tests other scripts.
- No comments in code, including `///` and `// SAFETY:`. The pre-commit hook deletes them. Use clear names; put non-obvious reasons in `docs/`.
- Standard Rust layout and naming. `cargo fmt` decides formatting.
- `src/core` never imports AppKit or `src/ui`.
- Low resource use is a feature. Justify every new dependency.
- During development, just run the scenarios you're working on. Pre-commit already covers the full suite, so no need to run everything manually before committing.

## Commits and pull requests

- One line, up to 60 characters: `feat(view): hide inline markers`. No body.
- Types: `feat`, `fix`, `refactor`, `perf`, `test`, `docs`, `chore`.
- Scopes, optional: `view`, `editor`, `sidebar`, `palette`, `search`, `core`.
- Never add agent attribution to commits or pull requests: no `Co-Authored-By`, session links or "Generated with".
- Never bypass hooks with `--no-verify`.

## Docs

Read the relevant file before changing its topic:

- `docs/design.md`: look, behavior, shortcuts
- `docs/architecture.md`: layers, data flow, threads, files on disk, resource targets
- `docs/settings.md`: the settings file, damaged files
- `docs/keys.md`: Enter, Backspace, numbering
- `docs/editor.md`: marker hiding, code colors, caret, selection, TextKit 2, IME, text offsets, tables, find, images

`docs/example.md` shows every supported element. Tests read it; extend it when adding an element.

Docs hold only what the code cannot tell you: intent, constraints and reasons.

- One topic per file, about 100 lines at most.
- State the reason next to the rule. No decision logs, plans, task lists, reports or module descriptions.
- Update docs in the same commit as the behavior. Rewrite outdated text; git keeps the history.
- Add a file only when a topic has non-obvious constraints of its own.
