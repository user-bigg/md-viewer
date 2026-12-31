# MD Viewer example

This file contains every element the viewer supports. Use it to check typography by eye; automated tests read it too. Some text is in Russian on purpose: Cyrillic has wider letters and takes two bytes per character.

## Paragraphs

Good typography is invisible. The reader notices the thought, not the letters, and moves from line to line without losing the place. A comfortable line holds about seventy characters: shorter lines break the rhythm, longer ones make the eye search for the next line.

Хорошая типографика незаметна. Читатель видит мысль, а не буквы, и переходит со строки на строку, не теряя места. Расстояние между абзацами больше, чем между строками, а заголовок стоит ближе к своему тексту, чем к чужому.

Inline styles: **bold**, *italic*, ***bold italic***, ~~strikethrough~~, `inline code`, `` code with a ` backtick ``, [a link](https://example.com) and an automatic link <https://example.com>.

More links: a bare address https://example.com, an email <mail@example.com>, [a file that opens here](design.md), [a heading below](#tables) and [a reference][example].

[example]: https://example.com

A backslash at the end of a line\
starts a new line in the same paragraph.

В русском тексте: **жирный**, *курсив*, ~~зачёркнутый~~, `код` и [ссылка](https://example.com). Emoji: 👋🏽 🚀 👨‍👩‍👧.

# Heading 1

Text after a first-level heading.

## Heading 2

Text after a second-level heading.

### Heading 3

Text after a third-level heading.

#### Heading 4

Text after a fourth-level heading.

##### Heading 5

Text after a fifth-level heading.

###### Heading 6

Text after a sixth-level heading.

## A heading with **bold**, `code` and a name long enough to wrap onto a second line

### Heading right after a heading
Text without a blank line after its heading.

Underlined heading 1
====================

Underlined heading 2
--------------------

Text after underlined headings.

## Lists

- A short item
- A long item that wraps onto the next line, so you can check that the second line starts under the text and not under the marker
- An item with **bold**, `code` and [a link](https://example.com)
  - A nested item
  - Another nested item
    - Third level
- Back to the first level

Нумерованный список:

1. Открыть файл
2. Прочитать длинный пункт, который не помещается в одну строку и поэтому переносится на следующую
3. Закрыть файл
   1. Вложенный пункт
   2. Ещё один

Other markers:

* An asterisk

+ A plus

1) A parenthesis

Numbers with two digits:

9. Ninth
10. Tenth
11. Eleventh

A list with paragraphs:

- First paragraph of the item.

  Second paragraph of the same item.

- Next item.

- An item with code:

  ```sh
  echo "inside a list"
  ```

## Tasks

- [x] Hide inline markers
- [x] Keep one `#` for every heading
- [x] Draw tables as a grid
- [ ] Задача с длинным описанием, которое переносится на вторую строку и должно остаться выровненным по тексту

## Quotes

> A quote of one paragraph. It is long enough to wrap, so the bar on the left should cover both lines without a break.

> First paragraph of a longer quote.
>
> Second paragraph with **bold** text.
>
> - A list inside a quote
> - Its second item
>
> > A nested quote.

> ### A heading in a quote
>
> | Table | in a quote |
> |---|---|
> | one | two |
>
> ```json
> { "code": "in a quote" }
> ```

## Code

```rust
fn main() {
    let name = "мир";

    println!("Hello, {name}!");
}
```

~~~diff
- removed line
+ added line
~~~

A long line and no language:

```
curl --silent --show-error --location --output example.md https://example.com/a/very/long/path/to/example.md
```

Indented code:

    first line
        second line, indented further

## Image

![Earth rising over the surface of the Moon](assets/earthrise.jpg)

*Earthrise, Apollo 8, 1968. NASA, public domain.*

A missing image shows its description:

![Description of a missing image](assets/missing.png)

An image inside a sentence, ![the Moon](assets/earthrise.jpg), shows its description too.

## Table

| Shortcut | Action | Действие |
|---|:---:|---:|
| `⌘O` | open | открыть |
| `⌘S` | save | сохранить |
| `⌘B` | sidebar | панель |
| `a \| b` | a pipe in a cell | черта |

A table that does not fit wraps text inside its cells:

| Element | Value | Reason |
|---|---|---|
| Column | centered, up to 640 pt, with margins of at least 80 pt | About 70 to 80 characters per line, which is comfortable to read |
| Код | `SF Mono` 14 pt, мягкая подложка | Моноширинный шрифт крупнее на вид, поэтому кегль **меньше** |

## Rule

Text before the rule.

---

Text after the rule.

## Hidden characters

A zero-width space in a pass​word, a bell  and a right-to-left override ‮ in the text.

- A list indented with tabs
	- Second level
		- Third level

## Edge cases

Escaped characters: \*not italic\*, \# not a heading, snake_case_name.

An unclosed **marker and a lone ` backtick.

Two lines of source
make one paragraph.

Two spaces at the end  
keep the lines apart.

<b>HTML</b> and &amp; stay as typed.
