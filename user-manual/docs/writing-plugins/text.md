# Selections & Text

## Reading selections

`(pane-selections pane)` returns `pane`'s selections as a list of opaque values whose positions are character offsets. Each selection has:

- an anchor and a head, each the start of a character (a letter with its combining marks is one);
- a start and an exclusive end, bounding what it covers;
- a primary flag.

A command that reads its buffer's selections declares a leading `pane` parameter and passes it on. `core:stdlib`'s helpers answer the common questions about the whole list. They are script functions of that plugin, which the user loads (see [Depending on another plugin](packaging.md#depending-on-another-plugin)):

```scheme
(define-command! "my-plugin/cursor-offset"
  "Log the cursor's offset when there is a single one-character cursor."
  (lambda (pane)
    (let ((sels (pane-selections pane)))
      (when (and (call! "stdlib/single-selection?" sels)
                 (call! "stdlib/all-single-char?" sels))
        (log! 'info "cursor at" (call! "stdlib/cursor-char-offset" sels))))))
```

To work with one selection (the primary one, say), pick it out and read it with `selection-anchor`, `selection-head`, `selection-start-char`, `selection-end-char` and `selection-primary?`, which need no plugin. `(char-offset->line pane offset)` converts a character offset to a line number:

```scheme
(define-command! "my-plugin/primary-line"
  "Log the line the primary selection's head is on."
  (lambda (pane)
    (let ((primary (call! "stdlib/primary-selection" (pane-selections pane))))
      (log! 'info "primary head on line" (char-offset->line pane (selection-head primary))))))
```

A selection's start and end make a range that `buffer-text` takes, to read the text the selection covers (see [Reading buffer text](#reading-buffer-text)).

See [Standard Library](../reference/standard-library.md#selections) for the full list of selection helpers.

## Reading buffer text

```scheme
(buffer-text pane)
(buffer-text pane #:range (hash 'start-char start 'end-char end))
```

Returns a buffer's live content as a string, unsaved edits included, not what's on disk. The string always ends with a newline, and its line endings are always `\n`, even for a file saved with `\r\n`.

With `#:range`, it returns only the characters from `start` up to but not including `end`, line breaks included. This reads the text a selection covers:

```scheme
(buffer-text pane #:range (hash 'start-char (selection-start-char sel)
                                'end-char (selection-end-char sel)))
```

```scheme
(buffer-lines pane)
(buffer-lines pane #:range (hash 'start-line start 'end-line end))
```

Returns the buffer's lines as a list, line endings stripped: all of them, or with `#:range`, a 0-based, end-exclusive slice. `(buffer-lines pane #:range (hash 'start-line 10 'end-line 40))` returns lines 10 through 39. `(pane-viewport-range pane)` returns a range of the same shape, so this reads only what's on screen:

```scheme
(buffer-lines pane #:range (pane-viewport-range pane))
```

- `(buffer-line-count pane)` returns the number of lines `buffer-lines` returns, without fetching them.
- `(buffer-char-count pane)` returns the buffer's length in characters, the final line break included.
- `(line->char-offset pane line)` returns the character offset where a 0-based line starts. Use it for the functions that take offsets when all you have is a line number, like [`set-extra-highlights!`](../reference/plugin-api/decorations.md), which highlights ranges of a buffer's text.

[Buffers, panes & selections](../reference/plugin-api/buffers.md) has the exact rules and errors for each.

## Editing text

When every selection gets the same change, compose commands with `call!`. `around-line` and `delete-char-forward` do the same thing at each selection, and so does `paste-text!`, which pastes text the way a terminal paste would.

When each selection needs its own change, compute the edits and apply them with `(edit-text! pane edits)`:

- Each edit is a hashmap of `'start-char`, `'end-char` and `'text`. An empty range inserts, and empty text deletes.
- Every range refers to the text before the call.
- The whole list is one edit that one `u` undoes.
- The selections in every pane showing the buffer follow the text.

[Editing & navigation](../reference/plugin-api/editing.md#editing-navigation) has the full rules.

### Example: Markdown headings

This command turns lines into Markdown headings. `G H` makes a level-one heading, and a count picks the level: `2GH` turns `Title` into `## Title`, and `### Title` into `## Title` too:

```scheme
(define (skip-char line i c)
  (if (and (< i (string-length line)) (char=? (string-ref line i) c))
      (skip-char line (+ i 1) c)
      i))

(define (heading-prefix-length line)
  (skip-char line (skip-char line 0 #\#) #\space))

(define (anchor-lines pane)
  (let loop ((sels (pane-selections pane)) (lines '()))
    (if (null? sels)
        (reverse lines)
        (let ((line (char-offset->line pane (selection-anchor (car sels)))))
          (loop (cdr sels)
                (if (and (pair? lines) (= line (car lines)))
                    lines
                    (cons line lines)))))))

(define (heading-edit pane line prefix)
  (let ((text (car (buffer-lines pane #:range (hash 'start-line line
                                                    'end-line (+ line 1))))))
    (and (> (string-length text) 0)
         (let ((start (line->char-offset pane line)))
           (hash 'start-char start
                 'end-char (+ start (heading-prefix-length text))
                 'text prefix)))))

(define-command! "my-plugin/markdown-heading"
  "Turn each selection's line into a Markdown heading. The count is the level."
  (lambda (pane count)
    (let ((prefix (string-append (make-string (min 6 (max 1 count)) #\#) " ")))
      (edit-text! pane
        (filter-map (lambda (line) (heading-edit pane line prefix))
                    (anchor-lines pane))))))

(bind-key! 'normal "G H" "my-plugin/markdown-heading" #:keymap "markdown-keys")

(register-hook! 'on-language-set
  (lambda (buffer lang)
    (if (equal? lang "markdown")
        (attach-keymap! buffer "markdown-keys")
        (detach-keymap! buffer "markdown-keys"))))
```

The keys go into a separate keymap, which the hook turns on in Markdown buffers only (see [Keys for one buffer](../key-bindings.md#keys-for-one-buffer)).

The helpers, in order:

- `skip-char` returns the first position from `i` on whose character is not `c`. `heading-prefix-length` calls it twice, to count a line's leading `#`s and the spaces after them.
- `anchor-lines` lists the line of each selection's anchor, once per line. Selections come in order and never overlap, so two on the same line are adjacent. `(pair? lines)` is true once the list holds a line to compare with.
- `heading-edit` builds the edit for one line, or gives `#f` for an empty line, since `and` stops at its first false value.

In the command, `(min 6 (max 1 count))` turns a count of `0`, which means none was typed, into level 1, and stops at level 6. `filter-map` is `map` that leaves the `#f` results out, so empty lines get no edit.

Each line needs something different: a heading loses its old `#`s, a plain line only gets new ones, and an empty line nothing. So for each line with text, the command builds one edit that replaces the line's leading `#`s and spaces with the new ones (an empty range when there are none). `edit-text!` applies them all at once.

A cursor on the old `#`s moves to the start of the line, and any other cursor stays on its character.

## Comparing text

`(diff-lines old-text new-text)` compares two texts line by line, the way HUME treats file content. Every line ending counts as LF, and a missing trailing newline doesn't count as a change.

It returns the hunks where they differ, which is what a git-status indicator or a "changed since" view needs. Each hunk gives a range of lines on each side, their text, and the words that changed within them.

`(diff-buffer-lines pane ref-text)` returns the same, comparing `ref-text` against the current, unsaved content of `pane`'s buffer. It is faster than passing `(buffer-text pane)` to `diff-lines`, so use it in a hook that fires on every keystroke.

`(diff-words old-text new-text)` compares two short texts word by word, such as the two sides of one changed line, to highlight the words that differ rather than the whole line. For long texts, compare lines with `diff-lines` first.

[Diffing](../reference/plugin-api/editing.md#diffing) has the exact shape of each result. To draw hunks the way `core:git-diff` draws its own, see [core:git-diff](../core-plugins/git-diff.md).
