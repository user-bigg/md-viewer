# Keys while editing

`Enter` starts the next element, `⇧Enter` adds a line inside the same one.

| Where | `Enter` | `⇧Enter` |
|---|---|---|
| Paragraph, heading | new paragraph | new line |
| List item | next item; clashing numbers below shift | new line under the text of the item |
| Checkbox | next checkbox, unchecked | same as a list item |
| Quote | new paragraph in the quote | new line in the quote |
| Table | new row below; leaves the table from an empty last row | same as `Enter` |
| Code | new line with the same indent | the same |

- `Enter` in an empty item or quote leaves it, one level at a time.
- `⌫` at the start of a paragraph takes back a whole `Enter`: the blank line above goes together with its line break, and the paragraphs join. With several blank lines above it removes one at a time.
- `⌫` at the start of an item or quote removes the whole marker at once, because the reader does not see its separate characters. In a following line of the same item or quote it joins the line with the one above.
- `⇧Enter` writes `\` before the line break. Without it other Markdown viewers join the two lines, and the author would not know. Two spaces mean the same, but nobody sees them; typed by hand they are left alone. Where `\` would be plain text, as in headings, code and HTML, only the line break is added. The parser decides this.
- A `\` with nothing below it breaks no line, and other viewers print it. So it is shown as text, but pale like a marker while the caret is on the empty line below, because the next letter turns it into one. `Enter` or `⇧Enter` there removes it. `⌫` and `⌦` remove it together with its line break.
- Single line breaks in existing files are shown as line breaks, although other viewers join the lines. The text is edited in place, and the caret needs the lines of the source.
- A blank line between paragraphs is a 12 pt gap. When there are several, every second one is as tall as text, because `Enter` makes two: a gap and the line to write in. So the first letter moves nothing, and a quote bar covers the empty line. The last empty line of a quote is always as tall as text, so the bar shows how far the quote goes, and what follows keeps the same distance as after text. Characters that cannot be seen, such as spaces at the end of a line, change nothing. Only the text decides this, never the caret. Lines never change their height because the caret moves: the text below would jump, as if a line had been added or removed.
- In code, `Tab` goes to the next indent step and `⇧Tab` one step back; with a selection both move every line by the same distance, so the shape of the code stays. The step comes from the text, not from a setting: a document keeps the style of its author. It is the most common difference between the indents of neighbouring lines in the block, then in other blocks of the same language, then the custom of the language. A real tab is never mixed into code indented with spaces, because Python and YAML refuse it. Only in Go and Makefiles one tab in the block is enough to choose tabs.
- In a list, `Tab` moves the item with everything inside it under the item above, and `⇧Tab` brings it back one level. The indent follows the list, and numbers follow the new order. The result is parsed again before it is used: if any other line would change its place, the key does nothing.
- An empty nested item, `- ` under a line of text, underlines a heading in Markdown. The viewer still shows an item, because after `Enter` and `Tab` it is one, and the first letter makes it one everywhere.
- In a table, `Tab` and `⇧Tab` move between cells, and `Tab` in the last cell adds a row. `|` adds a column after the current one, because the pipe has the same meaning in the source. Type `\|` for the character itself.
- `⌫` never removes a hidden pipe. In an empty row it removes the row, in an empty column the column.
- Deleting a selection across several cells clears their text and keeps the grid. Selected whole rows are removed, except the header, which is only cleared. A selection that continues outside the table clears its cells and removes the text outside.
- A backslash typed before a hidden pipe gets a space after it. Otherwise it would escape the pipe and join two cells.
- `Enter` after a line like `| a | b |` turns it into a table.
- Text pasted into a cell stays in the cell: line breaks become spaces and pipes are escaped. Copied table rows become new rows, without the delimiter row.
- Cells copied together stay cells: pasted over a selection they fill it, pasted at the caret they fill empty cells or become a new row. They never overwrite text that was not selected. The app marks such a copy on the pasteboard, because a pipe alone proves nothing: `cat a | grep b` is text.
- Replacing text through the find bar escapes pipes inside a cell in the same way.
- The caret skips hidden table syntax: one arrow key press goes from the end of a cell to the next one.
- New lines use the newline style of the file: `\n`, `\r\n` or `\r`.
- Numbering changes only as far as numbers clash, and never crosses into another list. A gap the author left stays.
