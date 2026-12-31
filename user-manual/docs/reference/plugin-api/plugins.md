# Plugins & Versions

Every call here follows the Plugin API's [Conventions](../plugin-api.md#conventions).

## Plugin lifecycle

| Call | Effect |
|------|--------|
| `declare-plugin!` | `(declare-plugin! name [#:entry file] [#:commands names] [#:typed-commands names] [#:functions names] [#:events events] [#:languages languages] [#:text-formatters languages])`{.sig} Declare the triggers that load a plugin lazily. Call it in the plugin's `manifest.scm`, or in `init.scm` for a local `./file.scm` or to give an installed plugin custom triggers. See [Declaring a plugin](#declaring-a-plugin) |
| `load-plugin!` | `(load-plugin! name [#:config hashmap] [#:ref ref])`{.sig} Bring in an installed or core plugin: lazily when it ships a `manifest.scm`, at startup otherwise. `#:config`, a hashmap with symbol keys, is the only way to pass configuration. `#:ref` pins an installed plugin to a tag, branch or commit (see [Pinning a version](../../plugins.md#pinning-a-version)). See [Loading a plugin](#loading-a-plugin) |
| `loaded-plugins` | `(loaded-plugins)`{.sig} A list of the names of the plugins whose `plugin.scm` has finished loading, local files included; a plugin with only another `#:entry` file loaded is not listed |
| `declared-plugins` | `(declared-plugins)`{.sig} A list of the names of the plugins `load-plugin!` or `declare-plugin!` named, `core:*` included, installed or not; local `./file.scm` entries are not listed |
| `declared-plugin-ref` | `(declared-plugin-ref name)`{.sig} The `#:ref` the last `load-plugin!` of `name` passed, or `#f` |
| `plugin-config` | `(plugin-config)`{.sig} The `#:config` hashmap the user passed to `load-plugin!`, or an empty one. Works in the plugin's body and in every command, hook and callback it defines; raises anywhere else |
| `plugin-dir` | `(plugin-dir)`{.sig} The directory holding the calling plugin's files, or `#f` when HUME has no directory for that kind of plugin (a user plugin with no home directory set). Works where `(plugin-config)` does; raises anywhere else |

### Declaring a plugin

`name` is a plugin's id, such as `"core:lsp"` or `"user/repo"`, or the `./file.scm` path of a local file. Each keyword of `declare-plugin!` but `#:entry` is a trigger, and the first use of any of them loads the plugin:

- `#:commands`: a list of the names of the editor commands the plugin defines.
- `#:typed-commands`: a list of the names of its typed commands. A command with aliases is written as a list of its name and its aliases: `'(("word-count" "wc") "word-frequency")`.
- `#:functions`: a list of the names of its script functions.
- `#:events`: a list of hook names, as symbols, such as `'(on-buffer-open)`.
- `#:languages`: a list of language names. Setting a buffer's language to one of them loads the plugin. It also limits that file's hooks, `'buffer` completion sources, `(buffers)` and `(panes)` to buffers of those languages. `"*"` limits nothing.
- `#:text-formatters`: a list of the languages the plugin registers a [text formatter](ui.md#formatting-popup-text) for. A popup with text of one of them loads the plugin.
- `#:entry`: names another file of the plugin to load on its own triggers.

`declare-plugin!` raises and records nothing for:

- a declaration with no trigger (no commands, typed commands, functions, events, languages or text formatters);
- `#:entry` on a local `./file.scm`, or `#:config` (configuration comes only from `load-plugin!`);
- an entry declared twice, or a declaration after the plugin's `load-plugin!`;
- a command name, alias or function name already taken, or listed twice;
- an event about a buffer in `#:events` together with a `#:languages` list that does not include `"*"`;
- an installed plugin that has no file for the entry;
- in a `manifest.scm`, a declaration of any plugin but the manifest's own.

### Loading a plugin

`load-plugin!` raises for:

- a local `./file.scm` name (declare it with `declare-plugin!` instead);
- `#:entry` (a plugin's `manifest.scm` declares its entries);
- a `#:config` that is not a hashmap with symbol keys;
- `#:ref` on a `core:` plugin;
- a call from a `manifest.scm`;
- an installed plugin directory holding neither `manifest.scm` nor `plugin.scm`.

For the full picture (load timing, `#:config` semantics, dependency checks), see [Plugins](../../plugins.md), especially [How plugins are loaded](../../plugins.md#how-plugins-are-loaded), and [Depending on another plugin](../../writing-plugins/packaging.md#depending-on-another-plugin).

## Supporting several HUME versions

| Call | Effect |
|------|--------|
| `hume-version` | `(hume-version)`{.sig} The running editor's version as a hashmap of `'major`, `'minor`, `'patch` and `'commit`. `'commit` is the short git hash on a development build and `#f` on a release |
| `hume-version>=?` | `(hume-version>=? major minor patch)`{.sig} `#t` if the running editor is at least that version |

A development build reports the release it is heading toward: `(hume-version>=? 0 15 0)` is `#t` on a nightly of the 0.15.0 cycle. Use it to gate on a release.

To use something added after the latest release, check for it directly instead of comparing versions:

```scheme
(if (name-exists? "set-inlay-hints!")
    (set-inlay-hints! pane source hints)
    (log! 'warning "inlay hints need a newer HUME"))
```

Don't compare `'commit` values: hashes have no order.

## Platform

| Call | Effect |
|------|--------|
| `platform-os` | `(platform-os)`{.sig} The operating system HUME runs on, as a symbol: `macos`, `linux` or `windows` |
| `platform-arch` | `(platform-arch)`{.sig} The processor architecture HUME was built for, as a symbol, such as `aarch64` or `x86_64` |

```scheme
(when (eq? (platform-os) 'windows)
  (set-option! "shell" '("pwsh" "-NoProfile" "-Command")))
```

`cond-expand`'s feature identifiers can't stand in for `platform-os`: on Linux they include `gnu-linux` only for a build against the GNU C library.
