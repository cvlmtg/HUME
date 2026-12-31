# Writing Plugins

A plugin is Scheme, like your `init.scm`, so anything you write there you can package and share. These pages walk through writing one. [Plugins](plugins.md) covers installing and loading them, [Scripting Language](scripting.md) the Scheme a plugin is written in, and the [Plugin API](reference/plugin-api.md) lists every editor function with its arguments, results and errors.

## The smallest plugin

A plugin is a directory with a `plugin.scm`, the entry point HUME loads. An optional `manifest.scm` next to it makes the plugin lazy (see [Shipping a manifest](writing-plugins/packaging.md#shipping-a-manifest)). Loading a directory with neither file raises an error, and so does a manifest that declares a file the plugin doesn't have. The simplest `plugin.scm`:

```scheme
(define-typed-command! "hello"
  "Print a greeting from my plugin."
  (lambda ()
    (log! 'info "Hello from my plugin!")))
```

This registers `:hello`, typed at the `:` prompt.

## Trying your plugin

A plugin named `you/hello` is the directory `plugins/you/hello/` in HUME's data directory, by default `~/.local/share/hume/` on macOS and Linux (see [File locations](configuration.md#file-locations)). A plugin installed from GitHub lands in the same place, so a plugin you write there loads like any other:

1. Create `plugins/you/hello/` in the data directory, and save the code above in it as `plugin.scm`. The name has two parts with one `/` between them: yours, then the plugin's.
2. Add `(load-plugin! "you/hello")` to your `init.scm`.
3. Run `:reload-config`. `:hello` now prints the greeting.
4. After each change to the plugin's files, run `:reload-config` again.
5. When something is wrong, `:plugin-status` shows whether the plugin loaded or failed, and `:messages` has the error with its file and line.

To try a few lines before making a directory for them, write them in `init.scm`, where the same code runs.

With [PLUM](core-plugins/plum.md) loaded, its commands see the directory too:

- `:plum-cleanup-plugins` deletes every plugin directory holding a `plugin.scm` that `init.scm` doesn't name, so keep the `load-plugin!` line while you work on the plugin.
- `:plum-update-plugins` runs `git` in every plugin directory. It reports an error for a directory that is not a git clone and leaves its files as they are. In your own clone, it checks out the latest commit of `origin`'s default branch, or the `#:ref` you pinned, as a detached HEAD.
- `:plum-install-plugins` leaves an existing directory alone.

Published as the GitHub repository `you/hello`, the plugin installs for anyone with the same `load-plugin!` line and `:plum-install-plugins`.

## What every page assumes

### The plugin body

The code at the top level of a plugin's files is its *body*. It runs once, when the plugin loads, and registers what the plugin offers: commands, hooks, key bindings, completion sources. The procedures it registers run later, when a key, an event or a callback calls them.

### Buffer and pane values

Almost every editor function takes a buffer or a pane first, as one of two opaque values:

- A *pane value*, written `pane` in these pages, names a pane and the buffer it shows. A command gets one as its first argument, and `(focused-pane)` returns one.
- A *buffer value*, written `buffer`, names a buffer. Most hooks hand their handler one, since a buffer can change while no pane shows it.

A call that reads or changes a buffer, such as `buffer-text`, takes either, since a pane value stands for its buffer. A call that acts through a pane, such as opening a picker, takes a pane value only.

Pass on the value you were given rather than asking for the focused pane, because a hook can fire for a buffer that isn't focused.

[Buffer and pane values](reference/plugin-api.md#buffer-and-pane-values) in the Plugin API has the full rules.

### Where a call may run

- **Registrations** belong in the body, or at the top level of `init.scm`: `define-command!`, `define-typed-command!`, `define-function!`, `register-hook!`, `register-completion-source!`, and `bind-key!` without `#:keymap`. They raise inside a command, a hook or a callback.
- **Calls that read or change a buffer, a pane, a selection or a widget such as a picker** raise at the top level of `init.scm` and in the body of a plugin loaded at startup, since nothing is on screen then. Make them from a command, a hook or a callback.

[Where a call may run](reference/plugin-api.md#where-a-call-may-run) lists every case.

## Topics

- [Commands](writing-plugins/commands.md): the three kinds of command and how to define them, running other commands, registers and dot-repeat
- [Selections & Text](writing-plugins/text.md): reading selections and buffer text, editing it, comparing texts
- [Asking the User](writing-plugins/input.md): reading a character or a line, and custom pickers
- [Hooks](writing-plugins/hooks.md): reacting to editor events
- [Options](writing-plugins/options.md): setting and reading options
- [Files & Processes](writing-plugins/files-and-processes.md): reading and writing files, running programs
- [Completion](writing-plugins/completion.md): completion sources and shell dialects
- [Packaging a Plugin](writing-plugins/packaging.md): the manifest, entries, configuration and dependencies
