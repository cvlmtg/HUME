# core:git-diff

<img src="/core_git_diff.png" alt="core:git-diff in action" />

Live inline git diff. As you type, it compares the buffer against a git ref (default `HEAD`) and renders:

- gutter `+`/`~` signs, plus a boundary mark (`▁`/`▔`) for deletions
- deleted lines as virtual lines
- added/changed lines with a background tint
- word-level highlights inside changed lines

```scheme
(load-plugin! "core:stdlib")
(load-plugin! "core:git-diff")
```

Requires `core:stdlib` loaded first.

## Trusted folders

A repository's own settings can make git run programs, so the plugin runs git only in folders you trust. HUME names the repository in a warning the first time you open a file in it; until you run `:trust`, the file shows no diff and no branch. `:untrust` undoes it. See [Trusted Folders](../trusted-folders.md).

## Commands

| Command | Effect |
|---------|--------|
| `:toggle-git-signs [ref]` | Toggle gutter signs for the current buffer |
| `git-diff/toggle-git-signs` | The same without a ref, as an editor command you can bind to a key |
| `:toggle-inline-diff [ref]` | Toggle inline rendering (virtual deleted lines, word highlights, background tint) for the current buffer |
| `git-diff/toggle-inline-diff` | The same without a ref, as an editor command you can bind to a key |

- The typed commands take an optional git ref, e.g. `:toggle-inline-diff HEAD~2`, and Tab-complete branches and tags from the current buffer's repo.
- Giving a ref always turns that rendering on and points it at that ref. The two commands share the ref, and it sticks across a later bare toggle off and on.
- A file git doesn't track (untracked, new, or outside a repo) shows no diff.
- A commit or checkout made outside HUME shows when you switch back to the buffer or HUME regains focus.

The plugin ships no key. Bind the editor commands in your `init.scm`:

```scheme
(bind-key! 'normal "space i" "git-diff/toggle-inline-diff")
(bind-key! 'normal "space s" "git-diff/toggle-git-signs")
```

## Configuration

Configure with `#:config`:

```scheme
(load-plugin! "core:stdlib")
(load-plugin! "core:git-diff"
  #:config (hash 'signs #t 'inline #f 'ref "HEAD" 'branch-style 'parens))
```

| Option | Type | Default | Effect |
|---|---|---|---|
| `'signs` | boolean | `#t` | Whether gutter signs start on for each buffer |
| `'inline` | boolean | `#f` | Whether inline rendering starts on for each buffer |
| `'ref` | string | `"HEAD"` | The default git ref a buffer diffs against, until overridden per-buffer via the toggle commands |
| `'branch-style` | `'parens` or `'icon` | `'parens` | How the `"custom:git-branch"` statusline element writes the branch: `(main)` or `⎇ main` |

Inline rendering's background tint and word highlights need your theme to define colors for them; HUME's bundled themes do.

## Statusline element

| Element | Description |
|---------|-------------|
| `"custom:git-branch"` | The focused buffer's git branch, written as `'branch-style` says. It updates when you switch to a buffer, when you save it and when HUME regains focus, and is empty for a buffer outside any repo |

Add it to your own `configure-statusline!` call (see [Statusline](../configuration.md#statusline)).

## For plugin authors

These script functions are for writing a plugin of your own, not for everyday use. A plugin can check and turn on the inline diff, or draw diffs of its own the way `core:git-diff` draws them:

| Call | Effect |
|------|--------|
| `git-diff/inline-diff?` | `(call! "git-diff/inline-diff?" pane)`{.sig} `#t` when inline rendering is on for the buffer, `#f` otherwise |
| `git-diff/show-inline-diff` | `(call! "git-diff/show-inline-diff" pane ref)`{.sig} Turn inline rendering on against `ref`; it never turns it off |
| `git-diff/render-diff` | `(call! "git-diff/render-diff" pane source hunks)`{.sig} Draw `hunks` in the buffer as an inline diff |
| `git-diff/release-diff` | `(call! "git-diff/release-diff" pane source)`{.sig} Clear what `source` drew and bring the buffer's own inline diff back |

- `hunks` is the list that `diff-buffer-lines` or `buffer-revision-diff` returns (see [Diffing](../reference/plugin-api/editing.md#diffing)).
- `source` is a name of your plugin's own, so its drawing never mixes with `core:git-diff`'s.

Each `render-diff` call replaces what `source` drew for that buffer, and an empty list draws nothing. While a source draws, the buffer's own inline diff is hidden so changed lines don't show twice; the gutter signs stay.
