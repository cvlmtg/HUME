# Writing Plugins

A plugin is Scheme, like your `init.scm`, so anything you write there you can package and share. These pages walk through writing one. [Plugins](plugins.md) covers installing and loading them, [Scripting Language](scripting.md) the Scheme a plugin is written in, and the [Plugin API](plugin-api.md) lists every editor function with its arguments, results and errors.

## The smallest plugin

A plugin is a directory with a `plugin.scm`, the entry point HUME loads. An optional `manifest.scm` next to it makes the plugin lazy (see [Shipping a manifest](writing-plugins/packaging.md#shipping-a-manifest)). Loading a directory with neither file raises an error, and so does a manifest that declares a file the plugin doesn't have. The simplest `plugin.scm`:

```scheme
(define-typed-command! "hello"
  "Print a greeting from my plugin."
  (lambda ()
    (log! 'info "Hello from my plugin!")))
```

This registers `:hello`, typed at the `:` prompt.

## Topics

- [Commands](writing-plugins/commands.md): defining commands, running other commands, registers and dot-repeat
- [Selections & Text](writing-plugins/text.md): reading selections and buffer text, editing it, comparing texts
- [Asking the User](writing-plugins/input.md): reading a character or a line, and custom pickers
- [Hooks](writing-plugins/hooks.md): reacting to editor events
- [Options](writing-plugins/options.md): setting and reading options
- [Files & Processes](writing-plugins/files-and-processes.md): reading and writing files, running programs
- [Completion](writing-plugins/completion.md): completion sources and shell dialects
- [Packaging a Plugin](writing-plugins/packaging.md): the manifest, entries, configuration and dependencies
