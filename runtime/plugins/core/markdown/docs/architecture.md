# core:markdown — Architecture

## Decisions

- **Reveal by line:** every line a selection touches shows its source, in every mode, and
  a setext heading, a table or a fenced block reveals whole. A revealed heading keeps its
  bold and band; on the primary cursor's line the cursorline background wins over the band.
- **Inserts** (conceals with an empty range) follow the reveal rule: table borders, the
  outer bars of a table without outer pipes, the setext heading's glyph, and the bar of a
  quote line with no `>`.
- **Borders** go on the empty lines around a table, so the table keeps its height when it
  reveals.
- **Vertical motion:** `j` and `k` aim at the target line's revealed layout, since landing
  reveals it. Clicks use the drawn layout. Scrolling moves by drawn rows and lands at the
  column `j` and `k` would use.
- **Header rows:** a pinned heading draws its conceals and its search, diagnostic and
  extra highlights, but no inlay hints, virtual lines, line backgrounds or selections.
- **Rust surface:** `set-conceals!`, `syntax-captures` with `#:ranges`,
  `on-syntax-changed`, and for popups `register-text-formatter!` and `parsed-text-captures`.
  There is no query handle. Link paste rests on `on-paste`, which sees a paste before it
  lands, and renumbering after an edit on `on-text-changed`'s hunks.
- **Headings** come from the grammar: an `atx_heading` or a `setext_heading`, inside a
  quote or list item too. `G H` asks the parse for the heading each selected line belongs
  to, so the grammar tells an underline from a `---` break.
  - A plain line's new marker goes after its container prefix (`md-lists/container-of`),
    not at column zero.
  - An ATX heading's closing `#` run is in its text
    ([Node shapes](elements.md#node-shapes)), so `md-headings/closing-cols` reads it from
    the line, for `G H` and for a heading's link slug: the `#`s before the trailing blanks,
    with a blank or the marker before them. Removing a heading removes the run, and a new
    level keeps it.
  - A count of 1 or 2 rewrites a setext underline's run as `=` or `-`. A higher count
    joins the heading's lines into one ATX line, where each later line's prefix (its
    `block_continuation`, then its blanks) and the trailing blanks above it become one
    space.
  - A line of a code block, a table, an HTML block, front matter or a thematic break takes
    no edit (`md-headings/skip-query`). No heading of the document shares a line with one
    of those blocks, so leaving out their lines also leaves out a heading an injected
    layer found in one.
- **Edits that read the tree:** `G H`, `G X` and the inline style keys warn and edit nothing
  outside a Markdown buffer or without the grammars they read (`md-preview/tree-ready?`).
  `G H` and `G X` read `markdown`, and the style keys read `markdown.inline` too. Their
  edit depends on the parse: only it tells a heading from a fence line or a rule, and a
  style key that cannot see a span would wrap it again.
  - Enter, `o`, `O`, `g o` and renumbering stay quiet, since without the parse they run as
    plain line breaks, a miss or no change.
  - The preview toggle only flips a setting, and the missing grammar is warned about when
    the buffer opens.
- **Inline styles** toggle by the `markdown.inline` tree.
  - **Removing:** when the primary selection is inside a span of the style (the innermost
    one that contains it), one `edit-text!` deletes the delimiters of the span around
    every selection that is inside one. The grammar can nest a span of a style inside
    another of that style, so a span takes along each span of its style whose delimiters
    touch its own. A head on a deleted closing delimiter (a delimiter in its span's second
    half) lands on the character after the text, so `move-left` follows the edit. It moves
    every selection, so it runs only when every head is on a closing delimiter.
  - **Adding:** otherwise `trim-selection-whitespace` drops the blanks at the selections'
    ends (`**foo **` is not bold) and the selections of only blanks while another has
    text. `surround-add` then adds the style, once, with the marker's character and the
    marker's length as its count. A `move-left` follows when there is one selection of one
    character, and an `undo-selection-change` otherwise.
- **Column scans:** `md-preview/skip-while` walks a line in Scheme rather than calling
  `string-skip`. The runs it skips are a few characters, and a native that calls the
  predicate back for each one makes Enter in a list 4 to 7% slower
  (`benches/markdown_lists.rs`).

## Limitations

- Replacement text has no break points and does not wrap: a rule wider than the pane is
  cut, and a table row loses the break points its blanks gave it.
- Under soft wrap, a table wider than the pane draws a broken grid: borders and the
  delimiter row are cut at the pane edge, and rows wrap inside their cells.
- A border needs an empty line (blanks count as text) and a row of its table in the
  render's ranges. A top border also needs the line above its own line in the ranges, or
  no such line: only a returned table tells the plugin where a table ends.
- `string-width` measures a tab at a fixed width, so a tab in a cell breaks the alignment.
- Search, diagnostic and bracket highlights inside hidden text are not drawn on a line no
  selection touches.
- Dragging the mouse across concealed lines reveals them as the selection grows, shifting
  their columns under the pointer.
- The path menu also shows the other completion sources' items for the word before the
  cursor.
- Lines scrolled into view draw raw until the next render, `hook-viewport-debounce-ms`
  after scrolling stops.
- A table or fenced block is fetched and drawn whole by every render that reaches one of
  its rows, so a block longer than the viewport costs its full length each time.

## File layout

| File | Role |
|---|---|
| `manifest.scm` | Lazy activation on the language and the commands |
| `plugin.scm` | Config, hooks, command definitions, keymap and the link syntax given to `core:paths` |
| `lib/state.scm` | Per-buffer state (preview on or off, the generation of the last parsed tree), the grammars warned about, `md-preview/box-insert!` and `md-preview/memo` |
| `lib/queries.scm` | The block, inline, list and heading queries, capture accessors, [match grouping](#matches), the task-box rule, conceal order |
| `lib/blocks.scm`, `lib/inline.scm` | Block and inline captures to conceals, line backgrounds and highlights |
| `lib/table.scm` | Table captures to conceals |
| `lib/entities.scm` | The named entities replaced and the numeric references accepted |
| `lib/render.scm` | `md-preview/elements` (the [fenced-block filter](#fenced-blocks), conceal order), and the buffer render |
| `lib/text.scm` | `md-preview/elements` over a popup's text |
| `lib/destinations.scm`, `lib/links.scm`, `lib/paths.scm` | Link destinations, link paste, the destination a path completes in, and following links: [`links.md`](links.md) |
| `lib/lists.scm` | List prefixes, ending a list, renumbering, task boxes: [`lists.md`](lists.md) |
| `lib/list-commands.scm` | Enter, `o`, `O`, task toggles and the renumbering pass, applied to a buffer |
| `lib/headings.scm` | The heading each line belongs to, from the parse, and the edits that set or remove it |
| `lib/styles.scm` | The inline-style query, the delimiters a toggle deletes, and the toggle |
| `lib/cells.scm`, `lib/moves.scm` | Reading table rows, and the edits that move rows and columns: [`tables.md`](tables.md) |
| `lib/table-commands.scm` | Selecting cells and columns, and moving rows and columns, applied to a buffer |

`blocks.scm`, `table.scm`, `inline.scm`, `lists.scm`, `cells.scm` and `moves.scm` read no
buffer: lines come in as procedures.

## Rendering

`md-preview/render-buffer!` is the one path that draws a buffer. It runs on:

- `on-viewport-changed`, which Rust debounces by `hook-viewport-debounce-ms`, whenever the
  lines a pane shows change, header rows included;
- `on-syntax-changed`, debounced 50 ms per buffer, after every parse;
- the toggle command turning the preview on.

`on-buffer-open` draws nothing, since the first frame and the first parse follow it.
`on-buffer-close` drops the buffer's state, so a pending render does nothing. When the
buffer stays open with another language, it also clears the sources and detaches the
keymap. A buffer no pane shows is not drawn.

A render runs the block query over the `markdown` layers, then the inline query over the
`markdown.inline` layers, skipped without that grammar. The inline query also covers every
line of each table found, so a cell crossing the window edge is measured with its inline
conceals.

### Stale trees

The `on-syntax-changed` handler stores `(buffer-generation pane)` before its debounce, and
`md-preview/render-buffer!` skips the render when the buffer has moved on since, because
the pending parse fires the hook again. So a render does not make `syntax-captures` parse
on the spot, except when a parse lands in the same wake as an edit, since the handler then
stores the edited text's generation.

### Ranges

Each render replaces the three `"markdown-preview"` sources (conceals, line backgrounds,
extra highlights) whole, for every pane on the buffer. It covers every range of
`(buffer-viewport-ranges pane)` widened by one line on each side, and every header line as
given. `syntax-captures` returns a match once however many ranges reach it.

The widening keeps borders stable at the view's edges:

- **Above:** a table ending just above the top line comes back, so the empty top line
  carries its bottom border.
- **Below:** a table starting just below the last line comes back, so the empty line
  before it carries its top border. Under wrapping, a border wider than the pane takes a
  second row and pushes the table's first row off screen, so the border cannot depend on
  that row being shown.
- A header line opens a scope, so it never carries a border and the line above it is not
  fetched.

### Growing tables

The table of per-buffer states, a render's line memo and the numbers a renumbering hands
out are hashmaps held in boxes, and grow through `md-preview/box-insert!`. A buffer's state
is an `md-preview/buffer-state` record, replaced whole when it changes. A render fills its
line memo with one `buffer-lines` call per range and per table, so reading a line is
seldom a separate host call.

### Conceals

The render's steps build each conceal as an `md-preview/conceal` record, and
`md-preview/elements` turns them into the hashmaps `set-conceals!` takes, once each, at the
end. The sorts, merges and buckets read a conceal's start and end many times, and a record
field is read without a lookup by key. Building a record is a single allocation, not a
hashmap grown key by key.

## Popups

The editor calls the plugin's markdown text formatter once per popup text, the completion
menu's documentation box included. `text.scm` queries the whole text with
`parsed-text-captures` and returns the elements a buffer render would set, with
`'overlaps 'drop`. Nothing is stored and no hook runs. `'rule-width` applies and `'preview`
does not. Nothing in a popup reveals, and the popup wraps the drawn text, so a table wider
than the box breaks its grid.

## Widening by query roots

`syntax-captures` returns a match when its pattern's root overlaps a range, with every
capture of the match, inside the ranges or not. So the root decides how far past the
visible lines an element is fetched:

| Element | Root | Comes back |
|---|---|---|
| Headings | `atx_heading`, `setext_heading` | Those on the given lines, header rows included |
| Fences | `fenced_code_block` | Whole when one line is visible, for the band and the reveal |
| Tables | `pipe_table` | Whole when one row is visible, for the column widths and the reveal |
| Bullets, task boxes | their `list_item` | Those whose item overlaps the ranges |
| Quote markers, continuations, rules | themselves | Those on the visible lines; a code block's continuations also come back with the block ([Fenced blocks](#fenced-blocks)) |
| Inline delimiters | their construct, e.g. `(emphasis (emphasis_delimiter) @span-delimiter) @span` | Both delimiters of an emphasis starting on the last visible line |
| Links, escapes, entities, autolinks | themselves | Those overlapping the ranges |

## Overlapping conceals

An escape or entity inside a link's destination or title lies inside the conceal hiding
that part. `render.scm` orders conceals by start, longer first, and sets them with
`#:overlaps 'drop`, so the conceal hiding more wins and the dropped one lay in hidden text
anyway.

## Matches

`syntax-captures` returns one match per pattern match, enclosing node first. Where the
plugin needs a child with its parent, the pattern captures the parent too (a fence with
its hidden parts, a table with its rows and cells, a setext heading with its underline, a
span with its delimiters, a link with its text, a list with its ordered markers), and
tree-sitter repeats the parent in each child's match.

- `md-preview/runs` joins adjacent matches sharing a first capture into a run. Matches are
  sorted by their captures, so a parent's matches are adjacent.
- `md-preview/group` files each run under its first capture's name. A table's run groups
  its rows the same way.

## Fenced blocks

The block query also runs over layers injected into code blocks, so a fence whose info
string names `markdown` brings its headings and lists back too. The filter in `render.scm`
drops them:

- It keeps each `code_fence_content` not inside an earlier kept one: the outermost blocks.
- It drops every match whose first capture lies inside a kept content. A match's captures
  lie inside its first, and a block's own matches start outside its content.
- The inline captures go through the same filter, since an injected Markdown layer brings
  its own `markdown.inline` layers.

One match inside a content is kept: a `fence-continuation`, the `block_continuation` that
carries a quote's markers on each line of a code block inside a quote. An injected layer's
continuation lies inside its own block's content too, so a `fence-continuation` is kept
only when its own block's content is the only one containing it.
