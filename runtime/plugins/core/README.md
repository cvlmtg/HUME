# Core plugins

The plugins HUME ships with, all written in Scheme like any third-party plugin. None of
them get privileged access. Each has a README, and a split plugin also has a `docs/`
directory. This page covers what they have in common, so no plugin's doc has to restate
it.

For end-user setup and configuration, see the manual's
[Core Plugins](https://cvlmtg.github.io/HUME/core-plugins.html) page. For the general
plugin-authoring API (not core-specific), see
[Writing a plugin](https://cvlmtg.github.io/HUME/writing-plugins.html).

## Catalog

| Plugin | Purpose | Loads | Depends on |
|---|---|---|---|
| [`stdlib`](stdlib/README.md) | Shared helpers for plugin authors | lazy | none |
| [`plum`](plum/README.md) | Plugin/theme/grammar installer | lazy | `stdlib` |
| [`help`](help/README.md) | The user manual inside the editor, through `:help` | lazy | `stdlib` |
| [`lsp`](lsp/README.md) | Language server client | lazy | `stdlib` |
| [`lsp-install`](lsp-install/README.md) | Language server installer | lazy | `stdlib` |
| [`pickers`](pickers/README.md) | Fuzzy file/buffer/git pickers | eager | `stdlib` |
| [`git-diff`](git-diff/README.md) | Inline git diff decorations | lazy | `stdlib` |
| [`undotree`](undotree/README.md) | Undo history graph in the drawer | lazy | none (draws a revision diff when `git-diff` is loaded) |
| [`paths`](paths/README.md) | File path completion and link following in every buffer | eager | `stdlib` |
| [`markdown`](markdown/README.md) | Markdown drawn without its syntax | lazy | `stdlib` |
| [`colorizer`](colorizer/README.md) | Color literals painted with their color | lazy | `stdlib` |
| [`buffer-words`](buffer-words/README.md) | Buffer-text completion source | eager | `stdlib` |
| [`vim-keybind`](vim-keybind/README.md) | Vim muscle-memory keys | eager | `stdlib` |
| [`classic-paste`](classic-paste/README.md) | GUI-style clipboard/kill-ring split | eager | none |

"Loads": a **lazy** plugin ships a `manifest.scm`, so `(load-plugin! "core:x")` registers
its entry points and the plugin's code runs when one fires. An **eager** plugin has no
`manifest.scm`, so `(load-plugin! "core:x")` runs `plugin.scm` at startup. The next section
says why.

## Loading model

`load-plugin!` is the one call a user's `init.scm` makes for a core plugin. What it does
depends on the plugin's files:

- **With a `manifest.scm`**, the plugin loads lazily. The manifest's `declare-plugin!`
  calls list the commands, typed commands, script functions, events, languages, and text
  formatters that activate it, and the plugin's code doesn't run until one of those fires.
  `load-plugin!` never forces such a plugin to load at startup.
- **Without a manifest**, `plugin.scm` runs during `load-plugin!`.
- **With neither file**, the directory is an error.

A plugin is one unit of code. Its entry files (`plugin.scm`, and each file a manifest names
with `#:entry`) share one environment, private to the plugin, so every entry sees what an
earlier one defined. An entry file starts with an `(include "lib/…")` form for each file it
needs, in dependency order, and an included file includes nothing. A file two entries
include (`plum`'s `lib/helpers.scm`) is evaluated again when the second entry runs. So it
holds procedures and data read from files, never a registration a second evaluation would
repeat or state it would reset.

A plugin has no `manifest.scm`, and so loads eagerly, when what it adds has to be in
place before anything could trigger it:

- **Key bindings.** `pickers`, `paths`, `vim-keybind` and `classic-paste` bind keys in
  every buffer, and their `bind-key!` calls are in `plugin.scm`, which a lazy plugin does not run until a
  trigger fires. A `#:commands` trigger needs a key or a `call!` to reach the command first.
  `vim-keybind` mostly binds built-in commands, which a manifest cannot claim as its own.
- **Hooks and a completion source.** `buffer-words` registers both at load and defines no
  command. `paths` registers a source too, with the characters that trigger it.

A config can activate a plugin on a narrower trigger than its manifest's by calling
`declare-plugin!` with an explicit `#:commands`/`#:functions`/`#:events`/`#:languages`/
`#:typed-commands`/`#:text-formatters` list before the plugin's `load-plugin!` line.
`load-plugin!` then keeps that declaration, skips the manifest, and does not force the
plugin eager. A narrower `#:languages` also narrows the buffers the plugin works in. The
pitfall under [Depending on `core:stdlib`](#depending-on-corestdlib) applies when other
code depends on that plugin.

## Depending on `core:stdlib`

Each plugin's code runs in its own environment, so a plugin cannot read another plugin's
definitions. All cross-plugin calls go through `call!` by the name of a command or a
script function.

`(load-plugin! "core:stdlib")` is enough to satisfy a dependency, even for a call made
while the dependent plugin loads. When `call!` finds its target declared but not yet
loaded, it activates the target inline and retries (the lazy-miss retry).

A core plugin that depends on `stdlib` relies on `call!` raising for a name nothing
provides. With `core:stdlib` missing, the first stdlib call fails the plugin's load, or
the command that makes the call, with an error that names the stdlib function. See the
manual's
[Depending on another plugin](https://cvlmtg.github.io/HUME/writing-plugins/packaging.html#depending-on-another-plugin)
for the full mechanism.

**Pitfall:** if `core:stdlib` (or any dependency) is declared with an explicit
`#:functions`/`#:commands`/`#:events`/`#:languages`/`#:typed-commands`/`#:text-formatters`
list that omits a function or command a dependent needs, there is no activation stub for
it, and the dependent's `call!` raises even though the dependency is declared.

## Patterns shared across core plugins

A few implementation patterns recur across plugins because they all face the same
constraints. Each is written once here, and a plugin's doc refers to it by section title
instead of explaining it again.

### Per-buffer state

A plugin tracking state per buffer keeps one box holding a hashmap, keyed by the buffer
value, never by a pane value. A command's pane and a hook's buffer value for the same
buffer must resolve to the same table entry, so a helper that may be handed either keys by
`(pane-buffer x)`, which gives a pane's buffer value and returns a buffer value as it is.

A hashmap is persistent (`hashmap-set` returns a new map rather than changing the one it
is given), so adding or dropping a buffer means read-modify-write the whole box. Each
entry is a record. A record whose fields have setters changes in place, and a record
without setters is replaced in the box.

`git-diff` and `buffer-words` use this shape with records that change in place.

### Pane values vs. buffer values

Some hooks (`on-buffer-open`, `on-text-changed`, `on-buffer-close`,
`on-diagnostics-changed`, `on-inlay-hints-refresh`) hand their callback a buffer value,
which identifies a buffer and no pane showing it. A procedure that needs a pane (to read
the cursor, the viewport, or the live selection set) refuses a buffer value.
`apply-text-edits!`, `lsp-document-params`, `buffer-generation`, `get-buffer-option` and
`lsp-request!` need only the buffer and take either.

The standard resolution is `(buffer-panes buffer)`: `car` of the result if some pane shows
the buffer, otherwise a documented fallback (line 0, or skip the operation) if it isn't
shown anywhere. A caller that already holds a live pane (a command's leading argument, a
hook that does carry one) uses it directly, because re-resolving can pick a different pane
on the same buffer than the one the caller was given.

### Stale async work

A plugin that schedules a timer or spawns a subprocess has to handle the callback firing
after the state it was scheduled against has moved on:

- **The entry may be gone.** A buffer can close while a fetch or a walk is in flight.
  A write path serving a live read (a toggle command, an explicit user action) recreates
  a missing entry; a write path serving an async callback does nothing, since recreating
  state for a buffer that's gone would leak it.
- **Cancel the work a restart replaces.** `cancel-timer!` and `cancel-async!` stop a
  callback even once it is due, so a restart that cancels the timer or job it replaces
  never sees the old one fire.
- **Count generations when a restart cannot cancel.** When the code that restarts the
  work doesn't hold every timer or job it would have to cancel, give the entry a
  generation counter, bumped every time the operation restarts. A callback closes over the
  generation it started under and no-ops if the entry's generation has since moved on.
  `lsp`'s locations drawer numbers each refresh this way.

### List row scopes

A picker, drawer or menu row takes a scope only for what the row, or a part of it, means,
never for its look. Each meaning has the same scope in every list, and `:ls` follows the
same table.

| Meaning | `'scope` |
|---|---|
| Unsaved | `warning` |
| Current | `info` |
| Saved | `hint` |
| Secondary text, or a column that is only approximate | `comment` |
| Severity | `error`, `warning`, `info`, `hint` |
| Symbol kind | `type` |
| Git status | `diff.plus`, `diff.minus`, `diff.delta` |
| Keys | `markup.raw.inline` |

A row that is both unsaved and current takes the unsaved scope. The selected row takes the
list's style and no span carries a `'selected-scope`, because these scopes set a text
color chosen for the list's background, which can match the selected row's.

### Debouncing

Work that keeps per-buffer state uses `debounce-by` (keyed) rather than plain `debounce`
(global), keyed by buffer as under [Per-buffer state](#per-buffer-state), so one
buffer's edits never cancel another buffer's pending refresh. `git-diff`, `buffer-words`,
and `lsp`'s inlay hints do this. Work that feeds a single editor-wide slot, such as
`lsp`'s signature-help popup or locations drawer, uses plain `debounce`, because a keyed
timer per buffer would let two buffers' timers write into the same slot.

### Capture the target, don't re-read focus

A callback that runs later (a debounced fire, an async process result, a menu selection
after a network round trip) should capture the pane (and, where relevant, the buffer's
edit generation) at the moment the request was made, not re-read `(focused-pane)` when
the callback finally runs. The user is free to switch buffers while something is in
flight, and re-reading focus at completion time sends the result to wherever the user is
looking now instead of where it was requested. `lsp`'s code-action menu and `git-diff`'s
fetch/diff pipeline both follow this.

### Log severity

`log!` supports `'error`/`'warning`/`'info`/`'trace`. Route by how actionable the failure is
to the user, not by how verbose the plugin author wants to be:

- `'error`: the operation couldn't run (a required tool is missing, a process
  failed to start at all), or a typed argument names nothing the command can act on (an
  unknown name, an invalid or path-traversal name).
- `'warning`: something worth the user's attention that they did not just ask for (an
  unsafe name from a catalog or remote source, an orphan directory), or a failure the plugin
  cannot tell apart from an expected one (`git-diff`'s fetch for a typed ref, which fails
  the same way for a bad ref and an untracked file).
- `'trace`: an expected, common failure, such as `git cat-file` failing for an untracked
  file, which `git-diff` runs for every buffer. `:messages` shows it only when
  `messages-min-severity` is `trace`, and it never flashes in the status line or counts
  toward the unseen-errors summary.
- `'info` (via `Severity::Info`) is status-line only and never reaches `:messages`, so it
  suits status that need not outlive the moment it flashed by, and suggestions the user can
  ignore, such as `lsp-install`'s discovery hint.

## Pitfalls worth knowing before you hit them

- **JSON `null` decodes to the symbol `null`, not `#f`.** Check `(eq? res 'null)` for "no
  results" from an LSP response; a bare `(not res)` check will not catch it.
- **Lists are linked, not arrays.** Walk with `car`/`cdr`, never `list-ref` in a loop:
  indexing a linked list by position is quadratic in the list's length.

## Doc conventions for this directory

These READMEs are for contributors reading the plugin's source. What a user types, sees
and configures is the user manual's job; a README links to it and, beyond the tables its
shape lists below, does not restate it.

A plugin's `.scm` files carry a banner comment and, where useful, a one-line pointer to
the doc section that explains a given piece of code (`;;; see README.md's "X"`), never the
explanation itself. All prose (design rationale, algorithms, non-obvious gotchas) lives in
the plugin's README, or its `docs/*.md` for a plugin split into several.

Each plugin's README follows the same shape, skipping a section it has nothing for:

1. **`# core:<name>`**, then what it does and why, in a paragraph or two.
2. **`## Usage`**: a config snippet, then three bullets, **Depends on**, **Activates on**
   and **User docs**, in that order.
3. **`## Configuration`**: a `Key | Type | Default | Effect` table.
4. **`## Commands`**, or **`## Key bindings`** for a plugin that exists to bind keys: a
   `Command | Effect` table, with a leading `Key` column (and `Mode` before it when more
   than one mode is bound) when the plugin binds keys.
5. **`## Script functions`**: a `Call | Effect` table of the plugin's script functions.
   `stdlib`, whose functions the manual lists one by one, has a **`## Functions`** section
   that groups them instead (`Group | Entry | Functions`).
6. **`## How it works`**: concepts and algorithms, one `###` heading per topic.
7. **`## Design decisions`**: short "X, not Y, because Z" bullets for choices a contributor
   might otherwise second-guess.
8. **`## Known limitations`**.
9. **`## Implementation notes`**: terse bullets for function-level gotchas that don't fit
   the narrative above but are worth knowing before touching that code.

A plugin whose README would outgrow one read splits along its subsystems. Its README keeps
1-5 and ends with **`## Documentation`**, a `Doc | Covers` table of its `docs/*.md` files.
`docs/architecture.md` holds the file layout and what the subsystems share; each other
file covers 6-9 for its own area.

A doc names the code it describes (a function, a hook, a state field) rather than listing
every plugin that calls it, since such lists go stale with every new caller.
