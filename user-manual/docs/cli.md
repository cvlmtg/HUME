# Command-line Flags

HUME's command line is small: you configure almost everything in `init.scm`, not with flags. This page covers the `hume` command run from a shell. For the in-editor `:` prompt, see [Command mode](reference/command-mode.md).

## Synopsis

```sh
hume [OPTIONS] [FILE...]
```

## Arguments

| Argument | Description |
|----------|-------------|
| `FILE...` | One or more files to open, each optionally suffixed with `:LINE` or `:LINE:COLUMN` to place the cursor there, e.g. `src/main.rs:42:5`. With no arguments, HUME opens a scratch buffer named `*scratch*`. |

You can paste a `file:line:col` from a compiler, linter or `grep` straight onto the command line.

- Line and column are 1-based, matching the `line:col` the statusline shows. A `0` in either is a startup error.
- A path that exists on disk as typed always opens as-is, so a file named `notes:2024` is never split. Only a path that doesn't exist has a trailing position taken off.
- The position applies to the pane HUME starts with.

## Options

| Flag | Description |
|------|-------------|
| `--keys <STREAM>` | Headless mode: replays the key `STREAM` against a single `FILE` on an 80×25 screen, with no terminal, and writes the result to `--output`. See [Headless mode](#headless-mode). |
| `--output <PATH>` | Where headless mode writes the result. `--keys` and `--output` are always given together. A relative `PATH` is resolved against the shell's working directory at startup, so a `:cd` in the key stream does not move it. |
| `--config <FILE>` | Load configuration from `FILE` instead of the default `init.scm`. Not valid with `--no-config`. |
| `--no-config` | Skip `init.scm` and your language scripts: no plugins, no keybindings or settings from your config. Not valid with `--config`. |
| `-h`, `--help` | Print help and exit. |
| `-V`, `--version` | Print the HUME version (e.g. `hume x.y.z`) and exit. `:version` shows the same string inside the editor. |

- `--config`: your [language scripts](configuration.md#language-scripts) are read from the `languages` folder beside `FILE`. Themes and the data directory still resolve from the standard directories (see [Configuration](configuration.md#file-locations)). `FILE` must exist and be readable. A relative `FILE` is resolved at startup, and `:reload-config` re-reads that same path, even after a `:cd`.
- `--no-config`: useful to rule out your config while tracking down a bug. Language detection and syntax highlighting still work, and `:reload-config` refuses to run for the rest of the session.

## Headless mode

`--keys` runs HUME without a terminal. It opens `FILE` (which can carry `:LINE` or `:LINE:COLUMN`), types the key stream into it, and writes the resulting text to `--output`.

- **Config:** it loads your `init.scm` and plugins as an interactive session does. Add `--no-config` for a run that doesn't depend on your config. If your config or a plugin fails to load, no keys are replayed and `--output` is not written.
- **Messages:** every message HUME logs goes to stderr, trace detail included, and any error makes `hume` exit with status 1.
- **Clipboard:** the run has a clipboard of its own. What it yanks never reaches the system clipboard, and `p` never pastes from it.

In the key stream every character is one keystroke, a space included, and a line break or a tab character presses Enter or Tab. Other keys go in angle brackets, by the names `bind-key!` takes (see [Key-string grammar](key-bindings.md#key-string-grammar)): `<esc>`, `<ret>`, `<tab>`, `<backspace>`, `<up>`, `<pageup>`, `<f1>` and so on.

- Modifiers are written `<c-x>` or `<ctrl-x>` (Ctrl), `<a-x>` or `<alt-x>` (Alt), `<s-tab>` or `<shift-tab>` (Shift).
- `<lt>` types a literal `<`, and `<c->>` is Ctrl with `>`.
- Any other control character in the stream is an error.

## Environment

`HUME_RUNTIME` points HUME at a different runtime directory (see [Configuration](configuration.md#file-locations)).

HUME has no flags for the log level or the theme. The log is kept in memory only. Read it with `:messages` (see [Messages](files-and-buffers.md#messages)).

## Examples

```sh
hume README.md                # open a file
hume src/a.rs src/b.rs        # open multiple files
hume src/main.rs:42           # open at line 42
hume src/main.rs:42:5         # open at line 42, column 5
hume                          # scratch buffer
hume --version
hume --keys 'dwwx' --output out.txt --no-config in.txt   # headless replay, no config
hume --config ./demo.scm README.md                        # load an alternate init.scm
hume --no-config README.md                                # start with no plugins/keybindings
```
