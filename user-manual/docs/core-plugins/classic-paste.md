# core:classic-paste

GUI-style paste, if you'd rather keep the clipboard on its own keys. It rebinds `p` and `P` to paste the kill ring, and binds `Ctrl-v` and `Ctrl-Shift-v` to paste the system clipboard.

```scheme
(load-plugin! "core:classic-paste")
```

It also sets [`clipboard-joins-ring`](../reference/settings.md) to `never`, so text copied in another application stays off the kill ring. If you set `clipboard-joins-ring` yourself, your value wins.

## Commands

| Command | Default key | Effect |
|---------|-------------|--------|
| `classic-paste/ring-after` | `p` | Paste the kill ring after the selection |
| `classic-paste/ring-before` | `P` | Paste the kill ring before the selection |
| `classic-paste/clipboard-after` | `Ctrl-v` | Paste the system clipboard after the selection |
| `classic-paste/clipboard-before` | `Ctrl-Shift-v` | Paste the system clipboard before the selection. The key needs the kitty protocol |
