# core:markdown

Draws Markdown without its syntax, in the style of Obsidian's live preview: the lines a
selection touches show their source, and a code block or table shows its source whole
while a selection is inside it.

It also edits Markdown:

- a URL or path pasted over text becomes a link;
- with `core:paths` loaded, `g o` follows links and link destinations complete paths;
- Enter, `o` and `O` continue lists and quotes, and ordered lists renumber;
- keys toggle task boxes, headings and inline styles, select table cells and columns, and
  move table rows and columns (see [Commands](#commands)).

## Usage

```scheme
(load-plugin! "core:stdlib")
(load-plugin! "core:markdown" #:config (hash 'preview #t 'rule-width 40))
```

- **Depends on:** `core:stdlib`, for config validation and its selection queries.
- **Uses when loaded:** `core:paths`, to follow a link to a file or a URL and to complete a
  link's path (see [Without core:paths](docs/links.md#without-corepaths)).
- **Activates on:** the first `markdown` buffer, any command in `manifest.scm`, or a
  Markdown popup, which its text formatter draws. A manifest with `#:languages` cannot
  list a buffer event, so this one lists none.
- **Grammars:** `markdown` and `markdown.inline`. A missing one logs a warning once a
  session, naming `:plum-install-grammar`.
- **User docs:**
  [core:markdown](https://cvlmtg.github.io/HUME/core-plugins/markdown.html).

## Configuration

| Key | Type | Default | Effect |
|---|---|---|---|
| `'preview` | bool | `#t` | Whether the preview starts on in each buffer. Popups are drawn either way |
| `'rule-width` | integer ≥ 1 | `40` | How many `─` a rule draws at least, since a plugin cannot read the pane width. A rule written longer draws at its own length |
| `'continue-lists` | bool | `#t` | Whether Enter, `o` and `O` continue lists and quotes, and an edit renumbers the ordered items after it |

## Commands

The keys are bound in the `"markdown"` buffer keymap, which `on-buffer-open` attaches.
Enter, `o` and `O` are bound only with `'continue-lists` on.

| Mode | Key | Command | Effect |
|---|---|---|---|
| | | `:toggle-markdown-preview`, `markdown/toggle-preview` | Turn the current buffer's preview off, clearing what it drew, or back on |
| Insert | Enter | `markdown/enter` | Continue the list or quote, or end it on an empty item |
| Normal | `o`, `O` | `markdown/open-below`, `markdown/open-above` | Open a line continuing the list or quote |
| Normal | `g o`, without `core:paths` | `markdown/follow-link` | Follow the link under the primary cursor; a wiki or reference link runs `lsp/goto-definition` when a server can answer |
| Normal | `G X` | `markdown/toggle-task` | Check or uncheck task boxes |
| Normal | `G H` | `markdown/heading` | Toggle the lines between body text and a heading, or set their level with a count |
| Normal | `M B`, `M I` | `markdown/bold`, `markdown/italic` | Toggle bold or italic |
| Normal | `M C`, `M S` | `markdown/code`, `markdown/strikethrough` | Toggle inline code or strikethrough |
| Normal | `m i \|`, `m a \|` | `markdown/select-cell`, `markdown/select-around-cell` | Select the cell's text, or the cell with its pipe |
| Normal | `m \|` | `markdown/select-column` | Select the primary selection's column |
| Normal | `G T k`, `G T j` (or ↑, ↓) | `markdown/move-row-up`, `markdown/move-row-down` | Move table rows |
| Normal | `G T h`, `G T l` (or ←, →) | `markdown/move-column-left`, `markdown/move-column-right` | Move table columns |

## Text formatter

The plugin registers the `markdown` text formatter with `register-text-formatter!`. The
editor calls it for a popup's text, and it returns the popup's conceals, line backgrounds
and highlights.

## Documentation

| Doc | Covers |
|---|---|
| [`docs/architecture.md`](docs/architecture.md) | Decisions, limitations, file layout, rendering, popups, how the queries fetch and filter matches |
| [`docs/elements.md`](docs/elements.md) | What each element is drawn as, and the grammar's node shapes |
| [`docs/links.md`](docs/links.md) | Link paste, the destination a path completes in, following links, and the part `core:paths` plays |
| [`docs/lists.md`](docs/lists.md) | List and quote continuation, renumbering, task boxes |
| [`docs/tables.md`](docs/tables.md) | Reading table rows, selecting cells and columns, moving rows and columns |
