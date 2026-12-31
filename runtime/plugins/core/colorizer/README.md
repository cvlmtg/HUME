# core:colorizer

Paints color literals with the color they name. In every language it paints `#rgb`,
`#rgba`, `#rrggbb` and `#rrggbbaa`, and `rgb()`, `rgba()`, `hsl()`, `hsla()` and `oklch()`
calls. In the languages listed in `'named-languages` it also paints the 148 CSS named
colors. A literal's alpha is dropped. In a TOML buffer with a `[palette]` table, as a
theme file has, a quoted value that names one of the table's colors is painted with it.

## Usage

```scheme
(load-plugin! "core:stdlib")
(load-plugin! "core:colorizer" #:config (hash 'mode 'background))
```

- **Depends on:** `core:stdlib`, for config validation.
- **Activates on:** `on-buffer-open`, or either toggle command (`manifest.scm`).
- **User docs:** [core:colorizer](https://cvlmtg.github.io/HUME/core-plugins/colorizer.html).

## Configuration

| Key | Type | Default | Effect |
|---|---|---|---|
| `'enabled` | bool | `#t` | Whether painting starts on for each buffer |
| `'mode` | `'background` or `'foreground` | `'background` | `'background` paints the literal's background with the color and its text black or white, whichever reads; `'foreground` paints its text |
| `'named-languages` | list of strings | `'("css" "scss" "less")` | Languages whose buffers also paint color names, and paint a 3- or 4-digit literal with no `a`-`f` digit |
| `'max-render-chars` | integer ≥ 1 | `8000` | The chars of its lines one render may walk; a line that does not fit what is left is not painted, and a `[palette]` table longer than this is not read |

## Commands

| Command | Effect |
|---|---|
| `:toggle-colorizer` | Turn painting off for the current buffer, clearing its spans, or back on, painting at once |
| `colorizer/toggle` | The same procedure, bindable |

## How it works

### Files

- `plugin.scm` reads the config and registers the hooks and commands.
- `lib/render.scm` keeps the per-buffer state and the scopes already painted, and turns
  what the scanner finds into styles and spans.
- `lib/scan.scm` finds the literals and reads a call's arguments.
- `lib/palette.scm` reads a TOML buffer's `[palette]` table.
- `lib/convert.scm` turns a call's values into the bytes of an sRGB color, remembers each
  `oklch()` result, and holds `colorizer/box-insert!`, which the session tables grow
  through.
- `lib/names.scm` is the names table.

### Scanning

A render reads the lines every pane on the buffer shows: the `pane-viewport-range` of each
pane `(buffer-panes pane)` lists, in that order, then the `'headers` of
`(buffer-viewport-ranges pane)`, the lines scope header rows show. Each range keeps only
the lines no earlier range holds, so it becomes zero or more disjoint ranges and no line
is read twice. Each range is read with one `buffer-lines #:range`. The char offset of each
line is the previous line's plus its `string-length` plus one, starting at
`line->char-offset` of the range's first line.

Each line is scanned on its own, since a literal, a name and a call all start and end on
one line. `string-matches` finds the candidates on a line in one native pass, with a
pattern `scan.scm` compiles once at load. A candidate is one of:

- a `#`;
- a key of the functions table directly followed by `(`;
- for a `'named-languages` buffer, a key of the names table;
- for a buffer with a palette, a `=` through the quote that opens its value.

A line with no candidate is done. Otherwise each candidate is read by index from its
offset, the char before it included, by the same rules a walk from the line start applies
(below). A candidate that starts inside the last painted piece is skipped, so the next
candidate read is the next char a walk from the line start would reach.

A candidate never hides another literal. A `#` candidate is one char. Every char of a name
or call candidate after its first is a letter or its final `(`, and a literal never starts
at a letter after a letter. A `=` candidate ends at its quote, before the value's first
char. So a candidate the rules refuse leaves every later start to the next candidates.

A word char is an ASCII letter, an ASCII digit, `_` or `-`; every other char, non-ASCII
ones included, ends a word.

- **Hex literal:** a `#` whose previous char is neither a word char nor `&`, then 3, 4, 6
  or 8 hex digits, then a char that is not a word char, or the line end. A 3- or 4-digit
  literal with no `a`-`f` digit matches only in a `'named-languages` buffer.
- **Name:** in a `'named-languages` buffer, a run of ASCII letters bounded by non-word chars
  whose lowercase is a key of the names table.
- **Function call:** `rgb`, `rgba`, `hsl`, `hsla` or `oklch`, in any case, after a non-word
  char and directly followed by `(`. A letter run that is a function name followed by `(`
  is read as a call first.
- **Palette name:** in a buffer with a palette, a `"` or `'` after a `=`, with only spaces
  or tabs between them, then the chars up to the next same quote on the line, when they are
  a key of the palette. The piece is the name without its quotes.

### Render budget

One render walks at most `'max-render-chars` chars of its lines, one budget for all its
ranges. It walks the ranges in the order above, each from its top: the focused pane's
lines first, then the rest of its tab, then the other tabs, then the header lines. A line
whose `string-length` is at most what remains claims it and is walked. A longer line is
skipped and gives no piece, and a later line that fits still claims.

### Function calls

A call's arguments follow CSS Color 4. Whitespace and `/* … */` comments may sit between
any two tokens. A value is a CSS `<number>` (an optional sign, digits with an optional
fraction or a leading `.`, an optional exponent), with `%` or, for a hue, `deg`, `grad`,
`rad` or `turn`; or `none`. The number's chars go to `string->number`. A number too large
for a float leaves the call unpainted, since the chroma search below would never end on an
infinite chroma.

After the first value, the next char picks the syntax:

- **A `,`** reads the legacy syntax: three values with a `,` between each, then an optional
  `, alpha`. `rgb` takes three numbers or three percentages, `hsl` a hue then two
  percentages, and `oklch` has no legacy syntax.
- **Anything else** reads the modern syntax: three values, then an optional `/ alpha`.
  `none` stands for 0.

Any of these leaves the call unpainted, and the walk resumes after its `(`:

- a `,` met in the modern syntax;
- a value with no `,` before it in the legacy syntax;
- a nested `(`;
- a word other than `none` or a unit;
- a unit the position does not take;
- the end of the line.

The scanner resolves each value's unit into the function's scale (an `rgb` channel, an
`hsl` saturation or lightness, and an `oklch` lightness in 0-1, a chroma where 100% is 0.4,
a hue in degrees), then hands the three to `lib/convert.scm`. The alpha is checked, then
dropped.

A call is painted as one piece, from its name through the `)`.

A `/*` with no `*/` before the line ends fails every call that reaches it. The walk of a
line remembers the first such `/*`, and a later comment on that line that opens at or after
it fails at once, so a line with many calls inside one unclosed comment is still walked
once.

### Palette names

A buffer has a palette when its `language` is `toml` and its text has a `[palette]` table
with at least one hex entry. `colorizer/read-palette` checks the language itself, so it
answers for any buffer.

One `buffer-search` finds the table: the first `[palette]` header line, with or without
blanks inside its brackets, and every line after it, up to the next line that opens a
table. One `string-matches` over that text finds the entries: a bare, `"…"` or `'…'` key
at the start of a line, a `=`, a quote and a `#`. A quoted key and a quoted value both end
at `colorizer/quote-end`, the next quote of the kind that opened them.

The `#` is read as a hex piece by the rule of a `'named-languages` buffer, whatever the
buffer's language. So `black = "#000"` names black, though in a buffer outside
`'named-languages` the `#000` stays unpainted. An entry that rule refuses names nothing.
The palette maps each key to that color.

A table longer than `'max-render-chars` chars is not read, and the buffer has no palette.
The table's chars do not count against the render budget.

The palette is kept with the buffer's state, beside the text of its table. A render whose
buffer generation or language is not the one of the last paint finds the table again, and
reads its entries only when the table's text is not the kept one. So a scroll reads nothing,
an edit outside the table costs one `buffer-search`, and an edit to the table reads its
entries once.

### Conversion

`lib/convert.scm` clamps each value as CSS does (channels, saturation and lightness to 0-1,
the chroma to at least 0, the hue modulo 360) and gives each channel the byte
`floor(v × 255 + 0.5)`, rounding half up as browsers do, where Scheme's `round` would round
half to even.

- **`hsl`:** CSS Color 4's `hslToRgb`.
- **`oklch`:** to OKLab (`a = C cos h`, `b = C sin h`), to linear sRGB through Björn
  Ottosson's matrices, then the sRGB transfer function. A color outside sRGB is mapped by
  CSS Color 4's "CSS gamut mapping to an RGB destination": `L ≥ 1` gives white, `L ≤ 0`
  black, and a color inside sRGB is kept. Otherwise a color within `JND = 0.02` of its clip
  (ΔEOK, the distance in OKLab) is the clip, and any other color searches its chroma by
  halving until the interval is under `ε = 0.0001`, keeping lightness and hue, and answers
  the last clipped candidate.
- **ΔEOK** takes the clipped color back to OKLab: the inverse transfer, the inverse matrices,
  and a cube root as `(expt x (/ 1.0 3))`. A clipped channel is never negative, so the cube
  root needs no sign handling.

The search measures each candidate in one pass that builds no list: `colorizer/let-srgb`,
the one forward conversion, binds the three channels as locals, and `colorizer/clip-error`
answers -1 for a candidate inside sRGB, or else the ΔEOK of its clip. A candidate inside
sRGB is its own clip, at a ΔEOK of 0 up to float error, which the search treats as below
JND. The search keeps the chroma of the last clipped candidate and converts it once more
for its bytes.

Each `oklch()` result is kept for the session, keyed by the call's three values, so a
render that shows a call again does not search again. A render of a screen of `oklch()`
calls shown before measured twice as long without that table, and one of calls shown for
the first time 5% shorter.

A chroma too large for the matrices gives NaN channels. The clamp maps NaN to 0, and a NaN
channel is never in gamut, so such a color still yields a byte.

The background mode's luminance uses the same inverse transfer.

### Styles and spans

Each color has one scope per mode, `colorizer.bg.rrggbb` or `colorizer.fg.rrggbb`, so two
literals of one color share it. The plugin remembers, for the session, each color it has
painted with its scope, and every span of a color reuses that one scope string. A render
sends the styles of the colors new to that table in one `set-scope-styles!` call, and none
when every color is known, since each call restyles the whole theme. Then one
`set-extra-highlights!` call replaces the buffer's spans, and the new colors join the table.

The session refuses a scope name it has not seen once it holds as many as it allows, and
`set-extra-highlights!` then stores nothing. The plugin catches that one refusal, logs a
warning once for the session, and paints again with only the colors in its table, each
already in the session. From then on a render drops every other color and sends no
styles. Any other error from the call is raised as it is.

The session tables, of the painted colors and of the `oklch()` results, are hashmaps held in
boxes, and grow through `colorizer/box-insert!`.

In `'background` mode the text is black when the color's WCAG relative luminance is above
0.179, and white otherwise.

### Refresh and liveness

`on-viewport-changed` and `on-language-set` render at once. `on-text-changed` renders
through a 50 ms `debounce-by` keyed by buffer, so a burst of edits renders once.

A render whose `buffer-generation`, language and ranges are those of the buffer's last
paint returns at once, calling no setter. The check is there because an edit that also
moves the view fires both hooks, and every pane on the buffer fires its own
`on-viewport-changed`. A toggle forgets the last paint.

`on-buffer-close` drops the buffer's state. A debounced render can fire after its buffer
closed, so a render checks `buffer-live?` before it reads or tracks the buffer.

## Performance

`hume-editor/benches/colorizer.rs` times one render, alone and followed by a frame, at
80x25 and 200x60, on:

- prose with no literal;
- one hex literal per line;
- one out-of-gamut `oklch()` per line;
- one minified CSS line of 500 to 16,000 chars;
- a minified line of the default budget on every line (`long_lines`, at the default
  budget);
- prose lines of 80 to 200 chars (`screen_<n>`);
- a bundled theme with the longest `[palette]` table (`theme`).

Each timed render follows a deleted char and its undo, so it paints a text it has not
walked. Two groups of rows scroll before each render instead. The
`scroll_render_then_frame` rows page down, so every render styles colors new to the
session and the next frame re-bakes the theme. The `wheel_render_then_frame` rows scroll
one wheel notch with wrapping off, so a render shows mostly lines the last one painted.

The default of `'max-render-chars`, 8,000, bounds what dense text costs. The `long_lines`
render takes about 9 ms on the efficiency cores
(`taskpolicy -c background cargo bench -p hume-editor --bench colorizer`), and 11.5 ms
with the frame after it, which leaves a 16 ms frame room for the rest of the editor's
work. At the default, a 200x60 screen of lines up to 133 chars (7,980) paints whole, and a
screen of longer lines loses its last lines.

Prose costs little per char, since only its candidates are read in Scheme. Every
`screen_<n>` render at 200x60 takes under 0.2 ms on those cores, and a Scheme walk of
every char in place of `string-matches` measured 8 to 24 times as long. Minified CSS has a
candidate every few chars, so one minified line takes 4.4 ms at 4,000 chars and 8.1 ms at
8,000.

A render's cost grows with the candidates it reads in Scheme. A call costs more than a
literal, and an out-of-gamut `oklch()` the most, for its chroma search: about 2 µs per
char of a line of such calls already converted, against about 1 µs for minified CSS.

The `theme` rows render `runtime/themes/github_dark.toml`, whose table has 159 entries in
4,572 chars. Each render follows an edit outside the table, so it finds the table and keeps
its entries: about 0.3 ms at 80x25 and 0.6 ms at 200x60 on the efficiency cores, against 0.1
and 0.2 ms for the same lines read with no palette. An edit to the table reads its entries
too, which adds about 1 ms, about 6 µs an entry.

## Design decisions

- **Id selectors are painted:** `#bad {` in a stylesheet paints like a color, since nothing
  tells the two apart in the text. `div#bad` does not, by the leading-char rule.
- **`#123` outside stylesheets:** a 3- or 4-digit literal with only decimal digits, such as
  an issue number, is painted only in a `'named-languages` buffer.
- **One line at a time:** a call must open and close on one line. Seeing a call that starts
  above the view or ends below it means reading lines around every view on every render,
  and color calls are written on one line in practice.
- **Every render walks its lines:** a table of the lines a render walked, for a later
  render of the same text, would cost every render an insert per line and save time only on
  a wheel scroll over short lines.
- **One budget per render, not per pane:** the budget bounds what one render costs, and a
  render covers every pane on the buffer, so a budget per pane would let a buffer shown in
  three panes take three times as long.
- **Color names come from the names table:** a name maps to hex through `lib/names.scm`.
  A palette entry named `red` changes what a quoted `"red"` value paints in its own buffer,
  and nothing else.
- **The palette is the buffer's own table:** a name a theme takes from the theme it
  inherits is not painted, since finding it means reading another file on every render of
  a new text.
- **Any key's quoted value:** a palette name is painted after any `=`, since a theme
  writes a color as `fg`, `bg`, an underline's `color` or a scope's whole value, under a
  key of any name.

## Known limitations

- `hwb()`, `lab()`, `lch()`, `oklab()` and `color()` are not painted, nor a call whose
  arguments need `var()`, `env()`, `attr()`, `calc()` or a relative color (`rgb(from …)`).
- A call written across several lines is not painted.
- A palette name is painted only as a quoted value directly after its `=`, and only when
  the buffer's own `[palette]` table defines it. A name from an inherited theme stays
  unpainted, as does one of the sixteen terminal color names, such as `red`, that the
  table does not define.
- A quoted value equal to a palette key is painted whatever its key, a theme's `inherits`
  and an underline's `style` included.
- A `[palette]` table longer than `'max-render-chars` chars is not read, nor a palette
  written as an inline table or with dotted keys.
- A line that does not fit what remains of the render budget is not painted, so a 200x60
  screen of lines longer than 133 chars, minified CSS among them, loses its last lines.
- The panes showing a buffer share one budget. When their lines need more, as on a terminal
  larger than 200x60 or with wrapping off over long lines, the panes after the focused one
  lose their lines first.
- The budget is sized on minified CSS. Text dense with out-of-gamut `oklch()` calls costs
  about twice as much per char, so a full budget of them takes more than one frame.
- Each color is a scope name, and the session holds a fixed number of them, about 65,000,
  shared with themes, grammars and other plugins. Once it is full, a color the plugin has
  not painted before stays unpainted.
