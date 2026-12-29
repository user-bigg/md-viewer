# Keys while editing

`Enter` starts the next element, `⇧Enter` adds a line inside the same one.

| Where | `Enter` | `⇧Enter` |
|---|---|---|
| Paragraph, heading | new paragraph | new line |
| List item | next item; clashing numbers below shift | new line under the text of the item |
| Checkbox | next checkbox, unchecked | same as a list item |
| Quote | new paragraph in the quote | new line in the quote |
| Code, table | new line | new line |

- `Enter` in an empty item or quote leaves it, one level at a time.
- `⌫` at the start of an item or quote removes the whole marker at once, because the reader does not see its separate characters.
- `⇧Enter` in text ends the line with two spaces. Without them, other Markdown viewers join the lines.
- A line cleared while editing keeps its full height until the caret leaves. Then it becomes a normal 12 pt gap.
- New lines use the newline style of the file: `\n`, `\r\n` or `\r`.
- Numbering changes only as far as numbers clash, and never crosses into another list. A gap the author left stays.
