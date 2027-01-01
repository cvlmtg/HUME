# Editing & Text

Every call here follows the Plugin API's [Conventions](../plugin-api.md#conventions).

## Editing & navigation

| Call | Effect |
|------|--------|
| `edit-text!` | `(edit-text! buffer edits [#:expect-generation gen])`{.sig} Replace char ranges of `buffer` as one edit. Each entry of `edits` is a hashmap of `'start-char`, `'end-char` and `'text`: an empty range inserts, and empty text deletes. See [Text edits](#text-edits) |
| `apply-text-edits!` | `(apply-text-edits! buffer edits [#:expect-generation gen])`{.sig} Apply a list of LSP `TextEdit`s, as JSON handles from a server's response (such as a `textDocument/formatting` result), to `buffer` as one edit. See [Text edits](#text-edits) |
| `goto-location!` | `(goto-location! pane loc)`{.sig} Move `pane` to `loc`. Returns the pane value now showing the buffer it jumped into. See [Going to a location](#going-to-a-location) |
| `goto-revision!` | `(goto-revision! pane id)`{.sig} Move `pane`'s buffer to revision `id` of its undo history (a number from `buffer-undo-tree`), across branches, carrying `pane`'s selections with it. Raises when the buffer has no such revision (never made, or dropped by the `undo-levels` limit) and when the buffer is read-only. Redo then follows the branch it entered |
| `insert-key!` | `(insert-key! pane key)`{.sig} Run `key`'s normal Insert-mode behaviour (indent-style-aware Tab, auto-pairs, auto-indented Enter, …) on `pane`, as if it had no Insert-mode binding; `key` is one chord in `bind-key!`'s syntax. Raises for a sequence of more than one key, and for a key with no default Insert-mode behaviour. `pane` must be the focused pane |
| `paste-text!` | `(paste-text! pane text)`{.sig} Paste `text`, a string or a list of strings, where you're typing, as a terminal paste would. See [Pasting](#pasting). `pane` must be the focused pane |

### Text edits

`edit-text!` makes a change that differs from one selection to the next. Commands and `paste-text!` can't, since they do the same thing at every selection (see [Example: Markdown headings](../../writing-plugins/text.md#example-markdown-headings)).

- Every range refers to the text before the call.
- The entries can come in any order, and two insertions at the same offset go in list order.
- One `u` undoes the whole list.

`apply-text-edits!` does the same with edits a language server sent. It decodes their positions with the encoding of the server that sent them, as [`apply-workspace-edit!`](../lsp-api.md#workspace-edits) does. A hashmap you build by hand (not pulled from a response through `json-ref`/`json-list`) has no encoding, so it is rejected.

Selections in every pane showing the buffer follow the text. A cursor where text is inserted moves past it. A cursor on replaced or deleted text lands where the new text starts.

A range edge inside a character made of several char offsets widens to cover the character, and an insertion inside such a character moves to its start. Text inserted at the very end of the buffer gets its own line break, and the buffer's last line break is never deleted.

Both calls work on `buffer` whether or not a pane shows it. Given a pane value whose pane still shows the buffer, they act through that pane. Given a buffer value, or a pane value whose pane now shows another buffer, the call raises while you are typing in Insert mode in that buffer or a paste is in progress there.

Both raise and change nothing for:

- an edit past the end of the buffer (for `apply-text-edits!`, an edit whose range ends on a line past the end), a range that ends before it starts, or overlapping ranges;
- edits from servers with different position encodings (`apply-text-edits!`);
- a read-only buffer, or a buffer where a `|` is running;
- a buffer whose generation is not `#:expect-generation`.

`#:expect-generation` guards against a stale edit. Given a `buffer-generation` value, the call fails if the buffer has changed since. It raises if the value belongs to another buffer or is not a generation.

With an empty list of edits, `apply-text-edits!`, `edit-text!` and `apply-workspace-edit!` change nothing and skip the changed-since check. They still raise for a value that is not this buffer's generation.

### Going to a location

`goto-location!` takes `loc` in one of three forms:

- an LSP `Location`/`LocationLink` JSON handle from a server's response;
- a hashmap of `'target`, a file path, `'line`, and either `'grapheme-col`, which counts characters as you see them, or `'char-col`, which counts char offsets. The path is:
  - never a URI such as `file://…`;
  - written as `./part:x` when it is relative and its first part holds a colon, since `part:x` alone reads as a URI;
- a hashmap of `'target`, a buffer or pane value, and `'char-offset`.

It returns `#f`, moving nothing, when the line `loc` names is past the end of its file. A `'char-offset` past the end of the buffer raises.

### Insert keys

`insert-key!` works only in Insert mode, from inside a command bound to an Insert-mode key. It lets a binding decide, when the key is pressed, whether to override the key's normal behaviour or fall back to it. For example, binding Tab to complete after a letter and insert a tab everywhere else:

```scheme
(define-command! "tab-or-complete" "Complete after a letter, else insert a tab."
  (lambda (pane)
    (if (letter-before-cursor? pane)
        (call! "completion-trigger" pane)
        (insert-key! pane "tab"))))
(bind-key! 'insert "tab" "tab-or-complete")
```

`letter-before-cursor?` is a helper you write yourself, not an editor function.

### Pasting

`paste-text!` does what pasting `text` would do at that moment:

- In Insert mode it goes in at every cursor, with no auto-pairs or auto-indent.
- In Normal and Extend mode it replaces each selection; at a cursor (a one-character selection) it goes in before the cursor.
- On the `:` prompt, in a prompt, a search or a picker, line breaks become spaces.

A list of strings, such as `read-register`'s, is placed the way `p` places a register: one string per selection when the counts match, all of them joined otherwise. A prompt always gets them joined.

Pasting into a buffer raises when the buffer is read-only or busy with a running `|`. The [`on-paste`](../../writing-plugins/hooks.md#rewriting-a-paste) handlers rewrite the text first, and it is in the buffer when `paste-text!` returns.

`paste-text!` ends a pending `on-next-char!` read without a character, as a terminal paste does.

What `.` repeats depends on where `paste-text!` ran:

- From an Insert-mode key's binding, `.` repeats it by running the binding again.
- From a hook or a timer during Insert mode, `.` repeats the paste.

For example, a key that inserts the working directory, in Insert mode and on the `:` prompt:

```scheme
(define-command! "insert-cwd" "Insert the working directory."
  (lambda (pane) (paste-text! pane (cwd))))
(bind-key! 'insert "ctrl-g" "insert-cwd")
(bind-key! 'command "ctrl-g" "insert-cwd")
```

## Registers

| Call | Effect |
|------|--------|
| `write-register!` | `(write-register! name values)`{.sig} Store `values` (a list of strings, one per selection) in register `name`. Values with no text empty the register |
| `read-register` | `(read-register name)`{.sig} The contents of register `name` as a list of strings, or `#f` if it's empty |
| `register-name?` | `(register-name? name)`{.sig} `#t` when `name` is a register `read-register` and `write-register!` accept, `#f` for any other string |
| `set-register-prefix!` | `(set-register-prefix! name)`{.sig} Target register `name` for the rest of the current command body's `call!`s. See [Register prefix](../../writing-plugins/commands.md#register-prefix) |

`write-register!` and `read-register` use the same list shape. A string a script writes pastes as whole lines when it ends in a newline, inline otherwise. So `(write-register! "3" (read-register "3"))` keeps the text but loses the shape of an entry that was yanked inline and happens to end in a newline.

The valid names are the set the [`"` register prefix](../../copy-and-paste.md#register-prefix) accepts:

- `0`–`9` and `q`, the default macro register. A recorded macro reads as a list of one string, its keys in the notation [Macros](../../copy-and-paste.md#macros) describes. Text written to one of these registers replays as the keys it spells.
- `k`, the kill-ring head. Writing it acts like a yank to the kill ring, so values with no text add nothing to it.
- `c`, the system clipboard. Reading it while the clipboard holds no text answers `#f`.
- `b`, the black hole. Writing it discards the values, with no message, and reading it answers `#f`.

Reading a register nothing was written to answers `#f`.

## Diffing

| Call | Effect |
|------|--------|
| `diff-lines` | `(diff-lines old-text new-text)`{.sig} The line-level hunks where `old-text` and `new-text` differ, as a list. See [Line hunks](#line-hunks) |
| `diff-buffer-lines` | `(diff-buffer-lines buffer ref-text)`{.sig} Same, with `ref-text` as the old side and the buffer's current unsaved content as the new side, faster than passing `(buffer-text buffer)` to `diff-lines` |
| `buffer-revision-diff` | `(buffer-revision-diff buffer id)`{.sig} The line hunks between revision `id` of the buffer's undo history (a number from `buffer-undo-tree`), as the old side, and the buffer's current content. Raises when the buffer has no such revision |
| `buffer-changes-since` | `(buffer-changes-since buffer generation)`{.sig} The hunks from the buffer's text when `generation` (a `buffer-generation` value of the same buffer) was read, as the old side, to its current text; `#f` when HUME can't say what changed. Raises for another buffer's value |
| `diff-words` | `(diff-words old-text new-text)`{.sig} The word-level hunks within a single changed line, as a list. See [Word hunks](#word-hunks) |

### Line hunks

Both texts are split into lines the way HUME reads a file: every line ending becomes `\n`, and a missing final line break doesn't count as a change. Unchanged lines are left out.

Each hunk is a hashmap of `'old-start-line`, `'old-end-line`, `'new-start-line`, `'new-end-line`, `'old-lines`, `'new-lines` and `'words`:

- `'old-start-line`/`'new-start-line` are 0-based line numbers, and `'old-end-line`/`'new-end-line` are the line after the hunk's last on each side, so a side's lines are `[start, end)`.
  - A pure insertion has an empty old range (`'old-start-line` equals `'old-end-line`). A pure deletion has an empty new range.
  - The empty side's line number is where the change happens, so it feeds straight into `set-signs!` or `set-virtual-lines!`.
- `'old-lines`/`'new-lines` are the text of those lines, without line breaks.
- `'words`, a hashmap of `'old` and `'new` spans, marks the words that changed inside the hunk. It is `#f` for a hunk too large to compare word by word.
  - An old-side span is a hashmap of `'line`, `'start-char-col` and `'end-char-col`: a line of the old text and char columns in it.
  - A new-side span is a hashmap of `'start-char` and `'end-char`: char offsets into the new text, counting each line ending as one character, ready for `set-extra-highlights!`.
  - Both are end-exclusive, and a span covering a whole line is left out.

### Word hunks

Each hunk of `diff-words` is a hashmap of `'old-start-char`, `'old-end-char`, `'new-start-char`, `'new-end-char`, `'old-text` and `'new-text`. The offsets are 0-based char offsets into `old-text` and `new-text`, and `'old-text`/`'new-text` hold the changed words.

- A pure insertion has an empty `'old-text`, and `'old-start-char` equal to `'old-end-char`.
- A pure deletion mirrors that on the new side.

`diff-words` is meant for short texts such as one changed line. For long texts, compare lines with `diff-lines` first.

[Comparing text](../../writing-plugins/text.md#comparing-text) has examples.

## Text & strings

Everyday string work (trimming, splitting on a separator, joining, case conversion, prefix and suffix tests) uses the standard string procedures and [SRFI 152](https://srfi.schemers.org/srfi-152/srfi-152.html)'s: `string-trim-both`, `string-split`, `string-join`, `string-upcase`, `string-prefix?`, `string-index`, `string-contains` and the rest. `string-length`, `substring`, and `string-ref` count Unicode characters (code points), not bytes or on-screen columns.

| Call | Effect |
|------|--------|
| `split-words` | `(split-words line word-chars)`{.sig} Every word in `line`, in order, split as the `w`/`b` motions and text objects split words, so a word here is what one of those would select. `word-chars` extends what counts as a word, like the buffer option of the same name (`""` for none), and raises for a value that option would refuse |
| `regex` | `(regex pattern)`{.sig} `pattern` compiled once, for `string-matches` and `buffer-search`. `pattern` is what you'd type at the `/` prompt: a regex, matching either case when it is all lowercase, or a literal after `v/`. `m/` is accepted and changes nothing, so a pattern written for `search-forward` works here too. Raises for an empty or invalid pattern. [Search navigation](../../moving-around.md#search-navigation) describes the regex syntax and these prefixes |
| `string-matches` | `(string-matches text re)`{.sig} Every match of `re` in `text`, in order, as a list of `(start . end)` pairs: the character offset where the match starts and the offset after its end, ready for `substring`. Matches don't overlap, an empty match is left out, and a match never ends partway through a character the editor shows as one, as `/` matches in a buffer |
| `string-common-prefix` | `(string-common-prefix strings)`{.sig} The longest start every string in `strings` shares, never ending partway through a character the editor shows as one (an accented letter written as two code points, an emoji sequence); `""` for an empty list |
| `string-fit` | `(string-fit s cells side)`{.sig} `s` cut to `cells` terminal cells as a picker or drawer cuts a row: `side` is `'head` or `'tail`, the end dropped behind a `…`. `s` unchanged when it fits. Never cuts through a character the editor shows as one |
| `string-width` | `(string-width s)`{.sig} How many terminal cells `s` takes, as a picker, menu or drawer row shows it |
