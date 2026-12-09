# Packaging a Plugin

## Shipping a manifest

A plugin that ships a `manifest.scm` next to its main file is lazy. The manifest declares the entry points that wake the plugin, and a user's `(load-plugin! "username/repo-name")` registers them.

```scheme
; manifest.scm
(declare-plugin! "username/repo-name"
  #:commands '("my-plugin/command" "my-plugin/other-command"))
```

A plugin with no `manifest.scm` loads eagerly. A user who wants different triggers declares them before their `load-plugin!` line (see [Choosing your own triggers](../plugins.md#choosing-your-own-triggers)), and their list replaces the manifest's instead of merging with it.

`#:languages` also decides where the plugin works once loaded:

- Its hooks skip every buffer of another language (see [Hooks](hooks.md)).
- Its `'buffer` completion sources are not called there.
- `(buffers)` and `(panes)` leave those buffers out.
- Its commands run in any buffer.

A user who declares their own languages changes both when the plugin loads and where it works.

Setting a buffer to one of those languages loads the plugin before any hook about that buffer could. So next to `#:languages`, the `#:events` list takes only the hooks about no buffer listed under [Hooks](hooks.md). Any other raises an error, unless the languages include `"*"`.

If your plugin reacts to a language but can't predict which ones a user cares about, `#:languages '("*")` matches any buffer with a detected language, and limits nothing once the plugin is loaded:

```scheme
; manifest.scm
(declare-plugin! "username/repo-name"
  #:languages '("*")
  #:commands '("my-plugin/command"))
```

`#:events` wakes a plugin on a hook (see [How plugins are loaded](../plugins.md#how-plugins-are-loaded)). A plugin that registers its own language server can't wake on `on-lsp-attach`, since nothing attaches to that server before the plugin has loaded. Waking on `on-text-changed` loads the plugin on the first edit in any buffer, not only one it cares about.

Keep `manifest.scm` to the `declare-plugin!` calls.

## Splitting a plugin into entries

A plugin can load in pieces. Give `declare-plugin!` an `#:entry` naming another `.scm` file in the plugin's directory, with its own activation entries, and that file loads only when one of them fires. A declaration without `#:entry`, or with `#:entry "plugin.scm"`, is for the main file, `plugin.scm`.

Spell every `#:entry` as the file is named on disk, letter case included. HUME compares the name as written, so `"Commands.scm"` for a file named `commands.scm` fails on every system, and a declaration naming a file the installed plugin doesn't have raises an error.

```scheme
; manifest.scm
(declare-plugin! "username/repo-name"
  #:languages '("*"))
(declare-plugin! "username/repo-name"
  #:entry "commands.scm"
  #:typed-commands '("my-install"))
```

Here `plugin.scm` runs when a buffer gets a language, keeping startup cheap. The heavier `commands.scm` runs the first time `:my-install` is used or its argument is completed with `Tab`.

Each file is loaded, rolled back on failure and reported on its own: a failing `commands.scm` leaves what `plugin.scm` registered in place. Every entry runs in the plugin's one environment, so `commands.scm` sees what `plugin.scm` defined, and each entry brings in the files it needs with `include` (see [Splitting code into files](../scripting.md#splitting-code-into-files)).

The user's `#:config` belongs to the plugin as a whole, and `(plugin-config)` returns the same value in every file.

## Configuring a plugin

Configuration comes only from the user's `load-plugin!`, as `#:config`: a manifest or `declare-plugin!` takes none. `(plugin-config)` returns that hashmap, with symbol keys such as `'disable-binding`, or an empty one if nothing was passed. It works in your plugin's code: its body, and every command, hook and callback it defines ([Plugin lifecycle](../plugin-api.md#plugin-lifecycle)).

Read it with `core:stdlib`'s config helpers rather than raw `hashmap-contains?` and `hashmap-ref`. They default a missing key, and raise an error naming your plugin and the offending key if the value has the wrong type:

```scheme
(unless (call! "stdlib/config-boolean" "my-plugin" (plugin-config) 'disable-binding #f)
  (bind-key! 'normal "C" "my-plugin/command"))
```

`stdlib/config-string`, `stdlib/config-enum`, `stdlib/config-integer`, and `stdlib/config-list` cover the other common shapes; see [Standard Library](../standard-library.md#plugin-configuration) for their signatures. This call runs in your plugin's body at load time, so without `core:stdlib` loaded your plugin fails to load (see [Depending on another plugin](#depending-on-another-plugin)).

Document the keys your plugin understands so users know what to pass.

## Depending on another plugin

A plugin can't load another plugin. If yours `call!`s another plugin's commands, tell your users to load that plugin in their `init.scm`, with `load-plugin!` or `declare-plugin!`.

`call!` activates a lazily declared dependency on demand, whether it runs at your plugin's top level or in a command a key press fires later. A `call!` to a command nothing provides raises, naming the command, so a missing dependency fails where it is first called. In your plugin's body that is at load time: the plugin fails to load and `:messages` reports it.

To name the missing plugin instead, check `(declared-plugins)`, the plugins named by `load-plugin!` or `declare-plugin!`, before the first call:

```scheme
(unless (member "core:stdlib" (declared-plugins))
  (error "my-plugin: requires core:stdlib, add (load-plugin! \"core:stdlib\") before it"))
```

This check fails at load time (startup or `:reload-config`) and names what's missing, even for a dependency used only from a command, which would otherwise fail the first time that command runs.

`(declared-plugins)` includes a plugin that is named but not installed, which `:plugin-status` shows as `absent`. A dependency declared with a narrower list than its own manifest may not provide the command you call, and the `call!` then raises the same way.

Don't check `(loaded-plugins)` for this: it lists a plugin only once its `plugin.scm` has loaded, so a dependency with a manifest is missing from it until something wakes it ([Plugin lifecycle](../plugin-api.md#plugin-lifecycle)).
