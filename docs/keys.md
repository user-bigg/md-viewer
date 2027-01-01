# Keys while editing

`Enter` starts the next element, `⇧Enter` adds a line inside the same one.

| Where | `Enter` | `⇧Enter` |
|---|---|---|
| Paragraph, heading | new paragraph | new line |
| List item | next item; clashing numbers below shift | new line under the item's text |
| Checkbox | next checkbox, unchecked | same as a list item |
| Quote | new paragraph in the quote | new line in the quote |
| Table | new row below; leaves the table from an empty last row | same as `Enter` |
| Code | new line with the same indent | same as `Enter` |

- `Enter` in an empty item or quote leaves it, one level at a time.
- `⌫` at the start of a paragraph undoes a whole `Enter`: the blank line above goes away along with its line break, and the paragraphs join. If there are several blank lines above, it removes one at a time.
- `⌫` at the start of an item or quote removes the whole marker at once, because the reader does not see its individual characters. On a later line of the same item or quote, it joins that line with the one above.
- `⇧Enter` writes `\` before the line break. Without it, other Markdown viewers join the two lines, and the author would not know. Two spaces mean the same thing, but nobody can see them; if typed by hand, they are left alone. Where `\` would be plain text, as in headings, code and HTML, only the line break is added. The parser decides this.
- A `\` with nothing below it does not break a line, and other viewers print it. So it is shown as text, but it turns pale like a marker while the caret is on the empty line below, because the next letter makes it one. `Enter` or `⇧Enter` there removes it. `⌫` and `⌦` remove it together with its line break.
- Single line breaks in existing files are shown as line breaks, although other viewers join the lines. The text is edited in place, and the caret needs the lines of the source.
- A blank line between paragraphs is a 12 pt gap. When there are several, every second one is as tall as a line of text, because `Enter` makes two: a gap and the line to write in. That way typing the first letter moves nothing, and a quote bar covers the empty line. The last empty line of a quote is always as tall as a line of text, so the bar shows how far the quote goes, and what follows keeps the same distance as it would after text. Invisible characters, such as trailing spaces, change nothing. All of this depends only on the text, never on the caret. A line never changes height because the caret moved: the text below would jump, as if a line had been added or removed.
- `⌘X` without a selection cuts the whole line of the source with its line break, as code editors do, so pressing it again takes the next line. A wrapped paragraph is one line. In a table it cuts the row; the header is only cleared, because the table cannot exist without it.
- In code, `Tab` goes to the next indent step and `⇧Tab` goes one step back; with a selection, both move every line by the same distance, so the code keeps its shape. The step comes from the text, not from a setting: a document keeps its author's style. It is the most common difference between the indents of neighboring lines in the block, then in other blocks of the same language, then the convention for the language. A real tab is never mixed into code indented with spaces, because Python and YAML reject it. Only in Go and Makefiles is one tab in the block enough to choose tabs.
- In a list, `Tab` moves the item with everything inside it under the item above, and `⇧Tab` brings it back one level. The indent follows the list, and the numbers follow the new order. The result is parsed again before it is used: if any other line would change its place in the structure, the key does nothing.
- In Markdown, an empty nested item (`- ` under a line of text) turns that line into an underlined heading. The viewer still shows an item, because after `Enter` and `Tab` that is what it is, and the first letter makes it one everywhere.
- In a table, `Tab` and `⇧Tab` move between cells, and `Tab` in the last cell adds a row. `|` adds a column after the current one, because that is what a pipe means in the source. Type `\|` for the character itself.
- `⌫` never removes a hidden pipe. In an empty row it removes the row, and in an empty column, the column.
- Deleting a selection across several cells clears their text and keeps the grid. Fully selected rows are removed, except the header, which is only cleared. A selection that extends outside the table clears the cells and removes the text outside.
- A backslash typed before a hidden pipe gets a space after it. Otherwise it would escape the pipe and join two cells.
- `Enter` after a line like `| a | b |` turns it into a table.
- Text pasted into a cell stays in the cell: line breaks become spaces and pipes are escaped. Copied table rows become new rows, without the delimiter row.
- Cells copied together stay cells: pasted over a selection, they fill it; pasted at the caret, they fill empty cells or become a new row. They never overwrite text that was not selected. The app marks such a copy on the pasteboard, because a pipe alone proves nothing: `cat a | grep b` is just text.
- Replacing text through the find bar escapes pipes inside a cell in the same way.
- The caret skips hidden table syntax: one press of an arrow key goes from the end of a cell to the next one.
- New lines use the file's newline style: `\n`, `\r\n` or `\r`.
- Renumbering goes only as far as the numbers clash, and never crosses into another list. A gap the author left stays.
