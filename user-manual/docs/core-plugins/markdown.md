# core:markdown

<img src="/core_markdown.png" alt="core:markdown in action" />

Draws Markdown without its syntax, in the style of a rendered preview, right in the buffer you edit, and helps you write headings, links, lists, task boxes and tables.

```scheme
(load-plugin! "core:stdlib")
(load-plugin! "core:markdown")
```

Requires `core:stdlib` loaded first. Load [`core:paths`](paths.md) too, to [follow links](#following-a-link) and to [complete their paths](#completing-a-link-s-path):

```scheme
(load-plugin! "core:paths")
```

It starts when you open a Markdown file, or when a Markdown popup opens with the `markdown` grammar installed.

It needs the `markdown` and `markdown.inline` grammars: install them with `:plum-install-grammar` if HUME warns that one is missing. Without `markdown.inline`, the headings, lists, quotes, rules, code blocks and tables are drawn and the emphasis, links and escapes stay as written.

## Preview

- A heading's `#` becomes its level as a glyph of one to six dots and a bar (`⠘▌` for a second-level heading) over a tinted band. A heading underlined with `===` or `---` gets the same glyph, and its underline becomes a line.
- Bullets become dots, task boxes become checkboxes, quotes get a bar, and horizontal rules become a line.
- Code fences give way to a background band, and tables are drawn as box grids.
- Emphasis, strikethrough and code spans lose their markers, and links show only their text.
- Escapes and entities (`\*`, `&amp;`, `&#65;`) show the character they stand for.

Every line the cursor or a selection touches shows its source, in every mode. While a selection is inside a code block or a table, the whole block shows its source.

The plugin also draws Markdown popups, such as a language server's hover, and Markdown documentation in the completion menu's documentation box. A popup shows no source, since no selection is in it.

These stay as written:

- ordered list markers (`1.`)
- bracketed text such as `[TODO]` or `[!NOTE]`
- entity names other than common ones such as `&amp;` and `&copy;`
- references to control characters
- Markdown inside a fenced code block

Tables have a few limits:

- A table wider than the pane draws a broken grid when soft wrap is on, and one wider than a popup always does.
- A table's top and bottom border appear only on an empty line next to it.
- A tab inside a table cell throws its column out of line.

The colors and bands come from the [theme](../themes.md#scopes-hume-adds); to change them without editing it, [style the scopes from your config](../themes.md#styling-scopes-from-your-config).

Only the lines on screen are drawn. After you scroll, the lines that came into view appear as written until `hook-viewport-debounce-ms` after you stop; lower it in [Settings](../reference/settings.md#global-options) to shorten the wait.

`:toggle-markdown-preview` turns the preview off for the current buffer, or back on.

## Pasting a link

Pasting a URL over selected text makes a link: select `foo`, paste `https://example.com`, and get `[foo](https://example.com)`. It works with `p`, `P` and your terminal's paste shortcut, and one `u` brings the selected text back.

Pasting the path of a file or folder does the same: over `foo`, `notes/todo.md` gives `[foo](notes/todo.md)`.

- A path makes a link only when the file or folder exists. It is read as [Following a link](#following-a-link) describes.
- The full path of a file in the project, such as `/home/me/project/docs/a.md`, is written from the project's root: `[foo](/docs/a.md)`. One outside the project pastes as plain text, and so does one that reaches the project through a symbolic link.
- A path to a heading works too: `notes/todo.md#today` makes a link when `notes/todo.md` exists.
- In a buffer not yet saved to a file, a URL or a full path makes a link, and a relative path doesn't.

A URL or a path with a space, or with a parenthesis that has no partner, goes between `<` and `>`, as Markdown needs.

A URL or a path pastes as plain text, making no link, when you paste it:

- over a URL or a link, which it replaces
- at a cursor
- over text that spans lines
- over text that holds a `[` or `]`, or ends with `\`

## Completing a link's path

With [`core:paths`](paths.md) loaded, a link's path completes as you type it. In a link's destination, right after `](` or `](<`, `Ctrl-Space` lists the files and folders next to the Markdown file. After a folder you have typed, such as `](notes/`, it lists the ones in that folder, and after `](/` the ones in the project's root. Typing `(` right after `]`, `<` right after `](`, or `/` after a folder's name, opens the list too.

- The list narrows as you type, and the letters need only appear in order, so `rdm` finds `README.md`.
- Start the name with `.` to list hidden files.
- A name with a space, or with a parenthesis that has no partner, goes between `<` and `>`. A folder's name gets only the `<`, so you can go on to a file inside it, which adds the `>`.
- Typing a space inside `<` and `>` closes the list; `Ctrl-Space` opens it again.

## Following a link

`g o` follows the link under the cursor. A link to a file or a web address needs [`core:paths`](paths.md), and without it `g o` shows an error:

- A link to a file, such as `[notes](notes/todo.md)`, opens the file. `%20` in it stands for a space. A path to a missing file or to a folder shows an error, and so does one that starts with two slashes.
  - A relative path is read from the Markdown file's folder.
  - A path that starts with `/`, such as `/docs/a.md`, is read from the project's root, as on GitHub: the git repository the file is in, or HUME's working directory outside one. It never starts from the root of your disk.
- A link to a line, such as `[main](main.rs#L12)`, opens the file at that line, and `#L12-L20` at the first line of the range.
- A link to a heading, such as `[today](notes/todo.md#today)` or `[intro](#intro)`, also moves to that heading.
  - The part after `#` is the heading's text as the preview shows it, written in lowercase, with spaces as `-` and punctuation dropped: `## [API](api.md) & more` is `#api--more`.
  - A second heading with the same text adds `-1`, a third `-2`, and so on.
  - A `#` alone, as in `[top](#)`, goes to the start.
  - When no heading matches, the file opens at its start and a warning says so. For a file that has just opened, the warning can take up to a second, and the cursor still moves to the heading if it turns up after that.
- A web address or a mail link, such as `[site](https://example.com)`, `<https://example.com>`, `[me](mailto:me@example.com)` or `<me@example.com>`, opens in the app your system uses for it: your browser, or your mail app. A link with any other scheme, such as `file:` or `tel:`, shows an error.
- A link to a picture, such as `![logo](logo.png)` or `[logo](logo.png)`, opens it in your system's image viewer. An SVG file opens in HUME, as source to edit.
- A wiki link, such as `[[todo]]`, and a reference link, such as `[docs][1]`, or `[docs]` with a `[docs]: …` line, go to the Markdown [language server](../lsp.md#install-a-server). marksman follows them only when the project's folder is a git repository or holds a `.marksman.toml` file. Any text in square brackets counts as a reference link. With no language server to ask, `g o` opens the [path or web address](paths.md#following-a-link-or-path) in the brackets, if there is one.

Elsewhere, with `core:paths` loaded, `g o` opens the [path or web address](paths.md#following-a-link-or-path) under the cursor, as in any buffer.

## Lists

### Continuing a list

In a list, `Enter` at the end of an item's line starts the next item: a bullet gets the same bullet, a numbered item the next number, and a task item an unchecked box. A nested item continues at its indent, and a quote line gets the next line's `>`. `o` and `O` open a line below or above in the same way.

`Enter` in the middle of an item's text moves the rest of the line to a new line of the same item, lined up under its text. It starts no new item.

`Enter` on an item with nothing after its marker or task box ends the list instead. The marker goes, and the items after it are renumbered to close the gap. On an empty quote line, it ends the quote.

### Renumbering

Changes to a numbered list renumber the items after them:

- Adding an item: a new item after `2.` turns the `3.` below it into `4.`.
- Changing an item's number: turning `3.` into `1.` makes the `4.` below it `2.`.
- Deleting an item, as `x d` does, closes the gap. Deleting the first item numbers the rest from its number.
- Indenting or outdenting an item numbers it in the list it moves to, `1.` as that list's first item, and closes the gap it leaves.

A change typed in Insert mode undoes together with its renumbering. After a Normal-mode change such as `r`, or a `.`, the first `u` undoes the renumbering and the second the change.

A list numbered `1.`, `1.`, `1.`, or with any one number on every item, keeps its numbers, since Markdown numbers it in order when it is shown. `Enter`, `o` and `O` give a new item in it the same number, and so does indenting or outdenting an item into it. Changing or deleting an item renumbers nothing.

## Task boxes

`G X` checks the task boxes on the lines your selections touch, or unchecks them all when the first box on the primary selection's lines is checked. When the primary selection's lines have no box, the first box of all decides. Lines without a box don't change.

`G X` needs the `markdown` grammar, and without it changes nothing and warns.

## Headings

`G H` turns the lines your selections touch into headings, or back into body text.

- Bare, the primary selection decides for all of them: a heading on any line it touches turns every line back into body text, and otherwise every line becomes `# `.
- With a count, every line becomes a `# ` heading of that level instead, so `3 G H` gives `### `, and a count above six gives `###### `.

How each kind of line changes:

- A heading closed with `#`s, as in `## Title ##`, loses them too when it turns back into body text.
- A heading underlined with `===` or `---` is a heading too: a bare toggle removes its underline. A count of 1 or 2 keeps the underline, as `===` or `---`, and a higher count makes it a `# ` heading of that level on one line.
- In a quote or a list item, the marker goes after the `>` or the list marker.
- The marker follows the line's indentation.
- A blank line, or a line in a code block, a table, a block of HTML, front matter or a horizontal rule, is left alone.

One `u` takes back the whole change. `G H` needs the `markdown` grammar, and without it changes nothing and warns.

## Inline styles

| Key | Toggles | Marker |
|-----|---------|--------|
| `M B` | bold | `**` |
| `M I` | italic | `*` |
| `M C` | inline code | a backtick |
| `M S` | strikethrough | `~~` |

- When the primary selection is inside text with that style, the key removes the style around every selection inside it, and leaves the other selections alone.
- Otherwise it wraps each selection in the style's marker, leaving the blanks at its ends outside, so a word selected with its space gets the style without the space. A selection of only blanks gets no style when another selection has text.
- With a bare cursor the character under it gets the style.
- In `***word***`, `M B` leaves `*word*` and `M I` leaves `**word**`.

`.` toggles the style where you are. Adding bold or strikethrough takes one `u` to undo. The style keys need the `markdown` and `markdown.inline` grammars, and without them change nothing and warn.

## Tables

Lines count as a table only below a header with a `---` row. Cells follow the text: `\|` is a `|` inside a cell, and `||` holds an empty cell.

### Selecting cells

- `m i |` selects the text of the cell each selection is in, without the blanks around it. In a cell of blanks only, it selects the blanks.
- `m a |` also takes the `|` before the cell and the blanks after it, so `d` removes the cell from its row.

Both drop the selections outside a table, and a selection in an empty cell (`||` with nothing between the pipes), which has nothing to select.

### Selecting a column

`m |` selects the cells of the primary selection's column, one per row, the header included.

- A cell of blanks only has its blanks selected.
- `m |` leaves out a row with no cell in that column, or with an empty cell (`||`) there, and tells you how many it left out.
- `m a |` on the whole column `m |` selects takes the column's `---` too, so `m |`, `m a |`, `d` deletes the column.

`m |` keeps the cell you were in as the primary selection. So with the cursor in a header cell, `m |` then `Ctrl-,` (kitty only) selects the column in every row below the header, and `x` then grows each selection to its whole row.

### Sorting rows

To sort a table's rows by a column, select the column with `m |` and run [`:sort`](../reference/command-mode.md#editing), or `:sort -r` to reverse. Each row moves whole, and the header and the `---` row stay where they are. A row `m |` left out splits the sort: the rows above it and the rows below it sort separately.

### Moving rows and columns

`G T` followed by a direction moves the rows or columns of a table that your selections touch, and your selections move with them.

| Keys | Moves |
|------|-------|
| `G T j` or `G T Down` | rows down |
| `G T k` or `G T Up` | rows up |
| `G T h` or `G T Left` | columns left, the `---` row included |
| `G T l` or `G T Right` | columns right, the `---` row included |

- A cell moves with the blanks around it.
- `G T j` and `G T k` never move the header row or the `---` row, and do nothing when a selection is on either.
- Nothing moves when a row or column would pass the edge of the table.
- A column moves only when every row has the cells it swaps; if one doesn't, HUME tells you how many rows are short.

`.` moves again.

After an edit on cells `m |`, `m i |` or `m a |` selected, `.` selects the cells in the same places again rather than the ones at the cursor. So after `m |` and `G T l`, `.` moves back the column that took the moved column's place.

## Jumping between headings

With a Markdown [language server](../lsp.md#install-a-server) installed (`:lsp-install markdown` installs marksman), the symbol keys jump between sections. `z s` lists the file's headings to pick one, and `z S` searches the headings of every Markdown file in the project as you type. marksman reads the files you haven't opened only when the project's folder is a git repository or holds a `.marksman.toml` file.

## Commands

The keys are bound in Markdown buffers only, in the keymap named `"markdown"`. Pass that name as `#:keymap` to rebind or unbind one; see [Keys for one buffer](../key-bindings.md#keys-for-one-buffer).

| Command | Default key | Effect |
|---------|-------------|--------|
| `:toggle-markdown-preview` | | Turn the [preview](#preview) off for the current buffer, or back on |
| `markdown/toggle-preview` | | The same, as an editor command you can bind to a key |
| `markdown/enter` | `Enter` (Insert mode) | Start the next list item or quote line, or end the list on an empty item. See [Continuing a list](#continuing-a-list) |
| `markdown/open-below` | `o` | Open a line below, continuing a list or quote |
| `markdown/open-above` | `O` | Open a line above, continuing a list or quote |
| `markdown/toggle-task` | `G X` | Check or uncheck the task boxes on the selected lines. See [Task boxes](#task-boxes) |
| `markdown/heading` | `G H` | Turn the selected lines into headings, or back into body text. See [Headings](#headings) |
| `markdown/bold` | `M B` | Toggle bold. See [Inline styles](#inline-styles) |
| `markdown/italic` | `M I` | Toggle italic |
| `markdown/code` | `M C` | Toggle inline code |
| `markdown/strikethrough` | `M S` | Toggle strikethrough |
| `markdown/follow-link` | `g o` | Follow the link under the cursor. With [`core:paths`](paths.md) loaded, `g o` runs `paths/follow-link` instead, which follows links too. See [Following a link](#following-a-link) |
| `markdown/select-cell` | `m i \|` | Select the text of a table cell. See [Selecting cells](#selecting-cells) |
| `markdown/select-around-cell` | `m a \|` | Select a table cell with the `\|` before it and the blanks after it |
| `markdown/select-column` | `m \|` | Select the cells of a table column. See [Selecting a column](#selecting-a-column) |
| `markdown/move-row-up` | `G T k` / `G T Up` | Move table rows up. See [Moving rows and columns](#moving-rows-and-columns) |
| `markdown/move-row-down` | `G T j` / `G T Down` | Move table rows down |
| `markdown/move-column-left` | `G T h` / `G T Left` | Move table columns left |
| `markdown/move-column-right` | `G T l` / `G T Right` | Move table columns right |

Called with `call!`, `markdown/follow-link` returns `#f`, doing nothing, when the cursor is on no link, or on a wiki or reference link that no language server can look up and that holds no web address or path to a file, so a key can run another command after it.

## Configuration

Configure with `#:config`:

```scheme
(load-plugin! "core:markdown"
  #:config (hash 'preview #f 'rule-width 60))
```

| Option | Type | Default | Effect |
|---|---|---|---|
| `'preview` | boolean | `#t` | Whether the preview starts on in each buffer. Popups and the completion documentation box are drawn either way |
| `'rule-width` | integer (≥ 1) | `40` | How many `─` a horizontal rule draws at least. A rule written longer than this is drawn at its own length |
| `'continue-lists` | boolean | `#t` | Whether `Enter`, `o` and `O` continue a list or quote, and changing or deleting an item renumbers the items after it |
