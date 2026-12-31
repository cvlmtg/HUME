# core:buffer-words

Offers every identifier already in the buffer as an Insert-mode completion. It works in any buffer, including a scratch buffer or a `.txt` file where `core:lsp` has no server to ask.

```scheme
(load-plugin! "core:stdlib")
(load-plugin! "core:buffer-words")
```

Requires `core:stdlib` loaded first.

The completions show when you press `Ctrl-Space` in Insert mode. To have a character open them as you type, make it a trigger of the plugin's completion source, `"buffer-words"`, with [`set-completion-triggers!`](../reference/plugin-api/completion.md) in `init.scm`:

```scheme
(set-completion-triggers! "css" "buffer-words" '(#\-))
```

With this, typing `-` after `margin` in a CSS file offers the `margin-left` and `margin-top` the buffer already holds.

With `core:lsp` loaded too, the candidates of both rank together in one menu, and `core:lsp`'s win a tie.

A capitalized word (`Apply`) is also offered in lowercase (`apply`), and the reverse, following the case you type. So a word capitalized only because it started a sentence is still found when you type it in lowercase mid-sentence. Words with an inner capital (`HashMap`) or in all caps (`MAX_LEN`) are offered only as written.

## Configuration

Configure with `#:config`:

```scheme
(load-plugin! "core:buffer-words"
  #:config (hash 'match 'string 'chars 8000))
```

| Option | Type | Default | Effect |
|---|---|---|---|
| `'match` | `'string` \| `'fuzzy` | `'string` | `'string` narrows by prefix as you type; `'fuzzy` scores subsequence matches like `core:lsp`'s candidates |
| `'chars` | integer (≥ 1) | `8000` | How much of a large buffer each indexing step reads around the cursor. Lower it to shorten the pauses on a huge buffer; raise it to index a large buffer in fewer, longer steps |
