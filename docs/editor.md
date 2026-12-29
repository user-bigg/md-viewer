# Editor

## Hiding markers

Markers stay in the text and are hidden with attributes only: a near-zero font size and a clear color. Copy, find and undo therefore work on the real source.

Styling must never change characters. That would put formatting into the undo history and could corrupt the file.

If near-zero fonts cause visual glitches, the alternative is to substitute displayed paragraphs through the `NSTextContentStorage` delegate.

## Restyling

- Restyle only the edited block and the blocks the caret entered or left. Restyling the whole document makes typing slow in large files.
- An edit can change the blocks after it: an opening code fence affects everything up to its closing fence. Compare the parsed blocks, not just the edited line.
- Do not restyle while the text view has marked text. It breaks input method composition.

- Undo changes the text without sending `textDidChange`, and selection callbacks can arrive before it. The text storage delegate marks parsed blocks as stale; refresh them before using their ranges, or styling runs out of bounds.

## TextKit 2

- The text view must stay on TextKit 2, which lays out only the visible part of the document.
- Accessing `layoutManager` on the text view silently switches it to TextKit 1. Use `textLayoutManager`; if it is nil, the switch has happened.
- `NSTextTable` also forces TextKit 1. Draw tables in a custom `NSTextLayoutFragment`.

## Offsets

The parser counts UTF-8 bytes and AppKit counts UTF-16 units. They differ for any non-ASCII text. Convert only in the offsets module, and test it with Cyrillic and emoji.
