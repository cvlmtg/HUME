# core:undotree

A navigable graph of a buffer's undo history in the bottom drawer. Enter on a row jumps the
buffer to that revision, across branches. With `core:git-diff` loaded, the buffer also
shows what the current revision changed.

## Usage

```scheme
(load-plugin! "core:undotree")
(bind-key! 'normal "z u" "undotree/toggle")
```

- **Depends on:** nothing. Draws the revision diff through `core:git-diff`'s script
  functions when they exist (see [Revision diff](#revision-diff)).
- **Activates on:** `:undotree` or `undotree/toggle` (`manifest.scm`).
- **Keys:** none. The two commands are the plugin's only entry points, so `init.scm` binds
  one, as above.
- **User docs:** [core:undotree](https://cvlmtg.github.io/HUME/core-plugins/undotree.html).

## Commands

| Command | Effect |
|---|---|
| `:undotree` | Open the drawer on the focused buffer's tree, or close it when it is open |
| `undotree/toggle` | The same function, bindable. The names differ because mappable and typed commands share one namespace |

## How it works

### Files

| File | Role |
|---|---|
| `manifest.scm` | Lazy activation on the two commands |
| `plugin.scm` | The drawer session, the two commands, the revision diff, and the hooks that keep the drawer current |
| `render.scm` | Pure data to rows: `undotree/render`. Calls no editor builtin |

### Graph

`undotree/render` takes the list `(buffer-undo-tree pane)` returns: one hashmap of `'id`,
`'parent`, `'age-secs`, `'current?` and `'saved?` per revision, ascending by id, never
empty. A revision's parent always has a smaller id, so walking the list newest first
visits every child before its parent. It returns an `undotree/rendered` record of these
fields:

| Field | Holds |
|---|---|
| `nodes` | The input hashmaps newest first, one per row. The plugin hands them to the drawer as its row keys |
| `render` | A `(render nodes budget)` procedure that formats the rows of those hashmaps, each at the graph row its id names. The plugin hands it to the drawer as its `#:render`, so only the rows the drawer shows are formatted |
| `row-of` | A procedure from a revision id to the index of its row, `#f` for an id the tree does not hold. A refresh uses it to keep the highlight on the same revision |
| `current` | The index of the current revision's row |
| `current-node` | That revision's input hashmap |
| `next-change-secs` | Seconds until the first age label changes, which arms the age timer (see [Refresh](#refresh)) |

The renderer keeps a list of lanes. A lane is the id of the parent a column of the graph is
waiting to reach, or `#f` when the column is free. For each revision, newest first:

1. Collect the lanes waiting for this revision's id. The leftmost is the revision's column,
   `c`; the others are merging lanes, `M`. With none waiting the revision is a branch tip
   and takes the first free column, appending one when there is none.
2. Draw one row, a cell per column. Column `c` is `o`, a merging lane is `'`, any other
   occupied lane is `|`, and a free column is blank. Between two cells the gap is `-` when
   `c <= i < max(M)`, else blank.
3. Point lane `c` at the revision's parent (free for the root), free every merging lane,
   and drop trailing free lanes.

Each row is, left to right:

- a space;
- the graph, padded to the widest graph;
- two spaces;
- two marker cells: `@` for the current revision, then `S` for the saved one (or the
  revision the file was first opened as), each blank otherwise. They sit in a column of
  their own so they stay visible next to a wide graph;
- a space;
- the age, right-aligned in a column as wide as the oldest revision's age and at least 3
  cells. An age in seconds, minutes or hours is at most 3 cells, and an age in days only
  grows with age, so the column fits every row without measuring each one.

Rows are displays, hashmaps of `'text` and `'spans`, styled with these scopes:

| Part | Scope | `'selected-scope` |
|---|---|---|
| The graph, without its padding | `markup.bold` | the row's, or `ui.menu.selected` when it has none |
| `@` | `diagnostic.warning.message-text` | `diagnostic.warning.message` |
| `S` | `diagnostic.info.message-text` | `diagnostic.info.message` |
| The row | | `diagnostic.warning.message` when it has `@`, else `diagnostic.info.message` when it has `S` |

Here the current revision is 4 and the saved one is 0:

```
 o          2m
 | o    @   4m
 | | o      6m
 | | o      7m
 | o-'      9m
 o-'     S 12m
```

A merge is drawn on the fork's own row (`o-'`), with no connector row between two
revisions. Every row is a revision, so a row always names a revision to jump to. A row
shows no revision number, since Enter jumps by row.

The graph depends only on each revision's id and parent, so `undotree/render` keeps the
layout of its last call: the graph rows as a vector oldest first, the width of the widest,
and each id's index into that vector. On a history of 1,000 revisions an undo with the
drawer open measured twice as long without it. Its key is the list of
`(id . parent)` pairs, newest first, the rows were drawn for. The key is the whole input to
the lane walk, so there is nothing to invalidate. The next call compares its own list with
the key:

- **Equal.** It reuses the layout. An undo, redo or jump moves only the markers, so it
  skips the lane walk; the markers and ages are formatted on every render.
- **The key plus a newest revision whose parent is the previous newest**, which is what an
  edit on the newest revision adds. The previous rows still hold: the previous newest
  revision started with no lanes, and with the new one waiting for it, it takes column 0
  with the same row and the same lanes after it. The new rows are the previous ones with
  `o` added at the newest end, at the same width, the new id indexes that row, and the walk
  is skipped.
- **Anything else**, such as an edit after an undo. The graph is laid out from scratch.

With `undo-levels` set, recording a revision past the cap trims the tree from the root end.
It drops a whole branch off the root that does not lead to the current revision, or, when
the root has one child, removes that child and gives its text and age to the root, which
keeps id 0. The root's row then stands for the oldest kept text, not the file as opened. A
promoted saved revision becomes the root, and `S` moves there with it. Once a trim drops
the saved revision, or overwrites the root while the root is the saved one, no row shows
`S`. The pair list changes, so the next render lays the graph out from scratch.

### Age

`undotree/format-age` floors whole seconds to the largest unit that fits: `Ns` under a
minute, `Nm` under an hour, `Nh` under a day, else `Nd`. These are the units `:earlier` and
`:later` accept.

### Session

One session at a time, since the drawer is one slot: an `undotree/session` record of the
drawer token, the pane the tree was last read from, the revision diff last drawn, and the age
timer. Every refresh reads the focused pane and replaces the record in one step, before it draws the diff, so an
error from the diff renderer leaves a session that matches the drawer.

Esc, `drawer-close!`, or another feature opening its own drawer, delivers `#f` to the
callback, along with the token of the drawer that fired. The session ends only when that is
its own drawer, so the `#f` of a drawer this session replaced does nothing. Enter acts on the
rows its drawer was last given.

Enter calls `goto-revision!` and leaves the drawer open. `goto-revision!` raises for a
read-only buffer, and the error reaches the user as any script error does; the session stays
open. Moving the highlight does not jump: a jump is a text change, which every pane of the
buffer, its syntax tree and its language servers follow.

### Refresh

The rows are re-rendered in place, keeping the highlight on the same revision number, or on
the current revision when that number is gone or the tree belongs to a different buffer.

- After a jump, through the next item: the jump moves the current revision.
- On `on-undo-history-changed` for the session's buffer. The editor runs that hook before
  it draws the next frame, so the text change, the `@` and the revision diff appear
  together. The event fires once per revision change, not per typed key, and also for an
  undo whose net change to the text is nothing, which `on-text-changed` would miss, for an
  `undo-levels` trim, and for a write, which moves `S`.
- When an age label changes while the session is open, so the ages keep up with the clock:
  every second while a revision is under a minute old, then every minute, hour and day.
  Each refresh arms the next one from `'next-change-secs`, and ending the session cancels
  it.
- On `on-buffer-enter`, which retargets the session to the buffer now shown.

Every refresh reads the focused pane. Enter jumps through the focused pane when it shows the
session's buffer, so a jump acts on the pane the user is in, even when the drawer was opened
from another pane of the same buffer or that pane has closed. When the focused pane shows
another buffer, Enter retargets the drawer to it and does not jump.

### Revision diff

While the drawer is open the buffer shows what separates the current revision from its
parent, drawn inline under the decoration source `"undotree"`: the parent's lines as
deleted lines, word highlights and a line tint. The source is the plugin's own, so a draw
or a clear leaves `core:git-diff`'s decorations alone. The hunks come from
`(buffer-revision-diff pane parent-id)`, so the parent's text is the old side and
the buffer's text the new, and `core:git-diff` draws them through its `git-diff/render-diff`
script function (see its
[Rendering another plugin's hunks](../git-diff/docs/rendering.md#rendering-another-plugins-hunks)).
The root has no parent and shows nothing. From the first draw until the session clears it
through `git-diff/release-diff`, `core:git-diff` hides its own inline diff of the buffer, so
changed lines are not drawn twice. On the root it stays hidden too, since a diff against git
there would read as the revision's own.

The plugin calls no other plugin's code unless `(name-exists? "git-diff/render-diff")`
and `(name-exists? "git-diff/release-diff")` hold. `name-exists?` reads the live
table of commands and script functions, where `core:git-diff`'s manifest declares both, so
they hold once it is loaded, even before it has run. Without them nothing is drawn and no error is raised;
opening the drawer shows one message in the status line saying to load `core:git-diff`. An
activation list for `core:git-diff` that leaves either function out makes the check fail
until `core:git-diff` activates by another trigger, since activation defines every command
and script function the plugin has.

The session remembers the buffer and revision it last drew, whether or not the draw
succeeded. Wherever the rows are re-rendered (after a jump, on a history change, on the age
timer, when the session retargets) the diff is redrawn only when the buffer or its current
revision differs from that, since a revision's text never changes. So the age timer never
redraws it, and a renderer that raised is not asked again until the revision changes. Its
error is reported and the drawer stays open.

Retargeting to another buffer first clears the diff of the buffer it leaves. Ending the
session clears it too, for a buffer that is still open. A session that never drew, because
`core:git-diff` was not loaded, has nothing to clear.

## Known limitations

- Without the `undo-persist` option the tree is in memory only, so it starts empty after a
  restart.
- Ages are relative: `buffer-undo-tree` reports each revision's age, not the time it was
  made.
- Opening any other drawer, such as the LSP references list, replaces this one.
- With `undo-levels` set, the root row stands for the oldest kept text, and once a trim
  drops the saved revision no row shows `S`.
