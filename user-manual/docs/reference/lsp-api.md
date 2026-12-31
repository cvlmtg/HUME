# Language Server API

The editor functions a plugin uses to register, configure and talk to language servers, rather than writing its own protocol client. Conventions (0-based positions, `!` suffix, buffer and pane values, symbols, [JSON handles](#json-handles)) follow the [Plugin API](plugin-api.md#conventions). To set up and use language servers, see [Language Servers](../lsp.md).

The rest of what a language server plugin calls is on the Plugin API page:

- the hooks `on-lsp-attach`, `on-lsp-detach`, `on-lsp-notification`, `on-inlay-hints-refresh` and `on-diagnostics-changed`, under [Hooks](plugin-api/hooks.md#hooks);
- `buffer-diagnostics`, `buffer-diagnostic-counts` and `set-inlay-hints!`, under [Diagnostics & decorations](plugin-api/decorations.md);
- `apply-text-edits!` and `goto-location!`, under [Editing & navigation](plugin-api/editing.md#editing-navigation).

## Registrations and server lists

| Call | Effect |
|------|--------|
| `register-lsp-server!` | `(register-lsp-server! name #:command cmd [#:args list] [#:init-options hashmap] [#:settings hashmap] [#:env pairs])`{.sig} Register or replace the server called `name` (non-empty, no whitespace), which `#:command` starts. Raises while the file in view is in an [untrusted folder](../writing-plugins/files-and-processes.md#untrusted-folders). See [Server registrations](#server-registrations) |
| `unregister-lsp-server!` | `(unregister-lsp-server! name)`{.sig} Queue removing `name`'s registration; removing a missing registration is no error. Its buffers detach, and a server left with no buffer stops |
| `set-language-servers!`<br>`set-default-language-servers!` | `(set-language-servers! language entries)`{.sig} `(set-default-language-servers! language entries)`{.sig} Set the ordered server list for `language`, or clear it with `#f`. Raises while the file in view is in an [untrusted folder](../writing-plugins/files-and-processes.md#untrusted-folders). See [Server lists](#server-lists) |
| `lsp-language-servers` | `(lsp-language-servers language)`{.sig} The servers `language` uses, in order, one hashmap each with its `'name`, plus `'only-features` or `'except-features` when its entry limits it. Unregistered names are left out |
| `lsp-server-registered?` | `(lsp-server-registered? name)`{.sig} `#t` if a server is registered under `name` |

### Server registrations

`register-lsp-server!` takes:

- `#:command` (required): the program to run, a string.
- `#:args`: its command-line arguments, a list of strings (default `'()`).
- `#:init-options`: the server's configuration, a hashmap, sent once when the server starts.
- `#:settings`: the server's configuration, a hashmap, sent once the server is ready. HUME also answers from it when the server asks for a piece of its configuration by name.
- `#:env`: environment variables for the server process, a list of `("NAME" . "value")` pairs, added to HUME's own environment.

Both hashmaps are written as [request params](#request-params) are.

A registration only says how to start a server. A language uses the server once the language's server list includes it.

- The later registration of a name wins, with one exception: a plugin's code (its body and hooks) never replaces or removes a registration made in `init.scm` or by a command you run, whatever the order.
- Registering a name again after unregistering it in the same run of your code starts a fresh server.

### Server lists

A server list's `entries` are server names, or hashmaps of `'name` and either `'only-features` or `'except-features`, a list of the feature names [Language Servers](../lsp.md#choosing-which-server-a-language-uses) lists. Both calls raise on an unknown feature, on both filters in one entry, or on a name listed twice.

When several lists are set for a language:

- A list from `init.scm` or a command you run beats a plugin's, whatever the order. Of two lists from the same place, the later replaces the earlier.
- A `set-default-language-servers!` list applies only while nobody has set a `set-language-servers!` list.
- `#f` clears only the caller's own list, so the next lower one applies again.

Registrations and lists apply once the code that made them finishes, but `lsp-server-registered?` and `lsp-language-servers` already see the ones made earlier in the same [run](plugin-api.md#runs).

## Running servers

A **server value** is an opaque value naming one server instance. `lsp-servers`, the `on-lsp-attach` hook and each `lsp-request-all!` result hand one out, and `#:to`, `lsp-server-name`, `lsp-capabilities` and `lsp-stop!` take one.

| Call | Effect |
|------|--------|
| `lsp-servers` | `(lsp-servers buffer)`{.sig} Every server attached to `buffer`, as server values, running or not, in order |
| `lsp-server-name` | `(lsp-server-name server)`{.sig} The name `server` was registered under |
| `lsp-server-status` | `(lsp-server-status)`{.sig} A list with one hashmap per server instance, in any state, with keys `'name`, a string, `'languages`, a list of language names, `'root`, the path of its project root, `'state` (`'starting`, `'running`, `'crashed` or `'dead`) and `'pending`, the number of requests awaiting an answer |
| `lsp-capabilities` | `(lsp-capabilities server)`{.sig} A JSON handle onto `server`'s `ServerCapabilities`, or `#f` while it is starting or after `lsp-stop!`. A crashed server keeps its last capabilities |
| `lsp-capability` | `(lsp-capability server #:feature f)`{.sig} `(lsp-capability server #:method m)`{.sig} What `server` advertises for the feature, or for the capability the method needs: `#t`, a JSON handle onto the provider's options (its `"triggerCharacters"`, say), or `#f`, under the same conditions as `lsp-capabilities`. Give one of the two keywords |
| `lsp-stop!`<br>`lsp-restart!` | `(lsp-stop! target)`{.sig} `(lsp-restart! target)`{.sig} Queue stopping, or stopping then restarting, a server. `target` is a server value (that running server), a buffer or pane value (every server attached to that buffer) or a server-name string (every running copy of it). `lsp-restart!` raises while the file in view is in an [untrusted folder](../writing-plugins/files-and-processes.md#untrusted-folders) |
| `lsp-show-status!` | `(lsp-show-status! pane)`{.sig} Open the `[lsp-status]` read-only view on `pane` once the call returns, if `pane` is still the one you're looking at; otherwise report an error in `:messages`. `pane` must be the focused pane |

## Requests

| Call | Effect |
|------|--------|
| `lsp-request!` | `(lsp-request! buffer method params callback [#:feature f] [#:to server] [#:unavailable 'empty] [#:allow-stale #t] [#:supersede key] [#:require-focus #t] [#:tracked token])`{.sig} Send a request to the first running server attached to `buffer` that can take it, and call `callback` as `(lambda (err result) ...)`. See [Sending a custom request](#sending-a-custom-request) |
| `lsp-request-all!` | `(lsp-request-all! buffer method params callback [#:feature f] [#:unavailable 'empty] [#:allow-stale #t] [#:supersede key] [#:require-focus #t] [#:tracked token])`{.sig} Send the request to every server that can take it, and call `callback` once, as `(lambda (err results) ...)`, when all have answered. See [Asking every server](#asking-every-server) |
| `lsp-supersede-key` | `(lsp-supersede-key)`{.sig} A new key for `#:supersede`, equal only to itself. Works from `init.scm` and a plugin's top level too |
| `lsp-cancel!` | `(lsp-cancel! buffer key)`{.sig} Cancel the pending request filed under `key` for `buffer`, as a new request under `key` would, without sending one. Does nothing when none is pending |
| `lsp-notify!` | `(lsp-notify! buffer method params [#:feature f] [#:to server])`{.sig} Send a notification, with no callback, to every running server attached to `buffer` that the method (a standard one is tied to its feature), `#:feature` and `#:to` allow |
| `lsp-route` | `(lsp-route buffer [#:feature f] [#:method m])`{.sig} Where a request of that feature or method would go now, as a hashmap of `'servers` and `'err`. That is either the servers it would reach, with `'err` `#f`, or no servers and the `'unavailable` error the request would get. Give at least one keyword. Like a request, it raises when `#:feature` comes with a standard method |
| `register-lsp-notification-hook!` | `(register-lsp-notification-hook! methods proc)`{.sig} Call `proc` as `(lambda (server method params) ...)` for server notifications whose method is `methods` (a string) or one of `methods` (a list of strings). Other methods are logged as unhandled unless a plain `register-hook!` handler takes them. As with `register-hook!`, call it at init or plugin load only. It is removed if your plugin fails to load |

### Sending a custom request

Any plugin can call `lsp-request!`, not only `core:lsp`'s commands, to reach a server extension `core:lsp` doesn't use. This command uses rust-analyzer's `rust-analyzer/expandMacro`, which expands the macro under the cursor and returns its generated code:

```scheme
(define-command! "rust-expand-macro" "Show the expansion of the macro under the cursor."
  (lambda (pane)
    (let ((route (lsp-route pane #:method "rust-analyzer/expandMacro")))
      (if (hashmap-ref route 'err)
          (log! 'info "expand macro:" (hashmap-ref (hashmap-ref route 'err) 'message))
          (lsp-request! pane "rust-analyzer/expandMacro" (lsp-position-params pane)
            (lambda (err res)
              (cond
                (err (log! 'error "expand macro:" (hashmap-ref err 'message)))
                ((eq? res 'null) (log! 'info "Not inside a macro"))
                (else (popup-show! pane (json-ref res "expansion"))))))))))
```

The pattern has four steps:

1. Check with `lsp-route` that a server can take the request. This lets you tell the user why nothing happened, such as "no LSP server attached to this buffer" or "rust-analyzer still starting".
2. Send a request built from `lsp-position-params` or `lsp-primary-range-params`.
3. Transform the server's response.
4. Hand the result to a UI or store function (`popup-show!`, `menu-show!`, `drawer-show-list!`, `apply-text-edits!`, `apply-workspace-edit!`, …).

[Results and errors](#results-and-errors) describes `err` and `res`, and [Request params](#request-params) what `params` may hold.

### Results and errors

`err` and `res` are never both set. `res` is a JSON handle: read a field with `json-ref`/`json-contains?`/`json-list`, not `hashmap-ref`. A `null` response arrives as the symbol `null`, not `#f`.

`err`, when set, is a hashmap with a `'kind` and a `'message`; read it with `hashmap-ref`, not `json-ref`. `'kind` says what went wrong:

- `'server` when the server answered with an error (its `'code` is then set too)
- `'timeout` when no answer came in time
- `'unavailable` when no server could take the request: none supports it, or they are all still starting. The message says which, such as "hover is not supported by rust-analyzer" or "rust-analyzer still starting"
- `'stopped` when the server stopped or crashed before it answered
- `'unsent` when the params could not be sent to the server

### Request params

`params` is a hashmap or a JSON handle. Inside it:

- a hashmap, with string or symbol keys, is a JSON object, and a list is a JSON array;
- a string, a number, `#t` and `#f` are themselves;
- a symbol is its name as a string, except `null`, which is JSON `null`;
- a JSON handle is the JSON it holds.

`#t` or `#f` as the whole `params` raises. A position or a range comes from one of the [`lsp-*-params` calls](#positions), which return such a hashmap: add your own keys to it with `hashmap-set`.

### Choosing the server

With several servers, the request goes to the first in the language's server order that is running and can answer it. The server is chosen when the request is sent.

A standard method such as `textDocument/hover` or `textDocument/formatting` is tied to its feature, named as in `set-language-servers!` (`'hover`, `'goto-definition`, `'format`, …). A server whose entry leaves that feature out, or that does not advertise it, is skipped. For any other method, name the feature with `#:feature`; giving it for a standard method is an error.

`(lsp-route pane #:method "textDocument/hover")` gives the servers such a request would reach, or the reason it would reach none.

To reach one server in particular, such as the one an earlier answer came from, get its value from `(lsp-servers pane)` and pass `#:to server`. `(lsp-server-name server)` gives its name, `(lsp-capabilities server)` its capabilities, and `(lsp-capability server #:feature 'completion)` what it advertises for one feature.

### Asking every server

`lsp-request-all!` sends the request to every server the method and `#:feature` allow, and calls back once all have answered. It takes the same keywords as `lsp-request!` except `#:to`. For several requests that should act as one, such as one per range of lines, use [`stdlib/lsp-batch`](standard-library.md#language-server-request-batches).

- `params` is one hashmap for all servers, or a non-empty list of `(server . params)` pairs, each server once, to give each server its own. The method and `#:feature` still decide which servers get the request.
- `results` holds one hashmap of `'server`, `'err` and `'result` per server, in the buffer's server order.

### Keywords

`#:unavailable 'empty` (default `'error`) is for a request the user did not ask for, such as completion or inlay hints. A request no server can take then calls back with no error instead of an `'unavailable` error, with the result `null` for `lsp-request!` and an empty `results` list for `lsp-request-all!`.

`#:supersede key` cancels the pending request filed under the same key for the same buffer, even when no server can take the new one. Every server the cancelled request went to gets `$/cancelRequest`, and that request's callback never fires, even when its answer had already arrived. A request for another buffer under the same key is left alone.

Each `(lsp-supersede-key)` call returns a new key that no other plugin's request, nor any of HUME's own, can share. Make one at your plugin's top level and pass it to every request it should replace. `(lsp-cancel! buffer key)` cancels the pending request under `key` the same way, without sending a new one.

`#:allow-stale #t` runs the callback even if the buffer changed after the request was sent. By default that answer is dropped.

Such an answer's positions describe the text the request was sent for, but `lsp-position->char-offset`/`lsp-range->char-range` read the buffer as it is now. After an edit they may land on different text. Before using a position, compare `buffer-generation` (with `equal?`) against the value you read when sending, and resend if it moved.

`#:require-focus #t` needs `buffer` to be a pane value, and raises for a buffer value. It drops the callback unless that pane is still the pane you're looking at, showing the same buffer, when the answer arrives.

`#:tracked token` takes a `track-position!` token for the position the request asked about. The token follows edits while the request is pending. It is forgotten once the callback has run (even if it raised) or the request ends without calling it, unless the callback calls `keep-tracked-position!`.

## Positions

| Call | Effect |
|------|--------|
| `lsp-document-params` | `(lsp-document-params buffer)`{.sig} `{"textDocument" {"uri"}}` for `buffer`. See [Positions](#positions) |
| `lsp-position-params` | `(lsp-position-params pane)`{.sig} `{"textDocument" {"uri"} "position" p}` for the primary cursor in `pane`. Pass it to `lsp-request!` before the buffer changes: a position taken before an edit is refused with an `'unsent` error. See [Positions](#positions) |
| `lsp-primary-range-params` | `(lsp-primary-range-params pane)`{.sig} `{"textDocument" {"uri"} "range" r}` for the primary selection alone in `pane` |
| `lsp-linewise-ranges-params` | `(lsp-linewise-ranges-params pane)`{.sig} `{"textDocument" {"uri"} "ranges" [...]}`: one range per linewise selection in `pane` (a run of touching selections becomes one). `"ranges"` is empty if none are linewise |
| `track-position!` | `(track-position! pane)`{.sig} Remember the primary cursor in `pane` through every edit, and return a token for it |
| `tracked-position-params` | `(tracked-position-params token)`{.sig} The `lsp-position-params` shape for where the remembered position is now. `#f` when `token` is `#f` or released, or when its buffer closed or was replaced |
| `untrack-position!` | `(untrack-position! token)`{.sig} Forget the position; a released token is a no-op |
| `keep-tracked-position!` | `(keep-tracked-position! token)`{.sig} Keep a position handed to `lsp-request!` with `#:tracked` after its callback; forget it later with `untrack-position!`. A released token is a no-op |
| `lsp-position->char-offset` | `(lsp-position->char-offset buffer position)`{.sig} The buffer's char offset for a `{"line" "character"}` position from a server's answer, or `#f` when the position is on the empty line after the buffer's final line break, or on a line past it. As the end of a range that place is valid: see `lsp-range->char-range` |
| `lsp-range->char-range` | `(lsp-range->char-range buffer range)`{.sig} A hashmap of `'start-char` and `'end-char` for a `{"start" ... "end" ...}` range from a server's answer. A column past the end of its line clamps to it, and an end may sit at the end of the buffer, `(line count, 0)`. `#f` when a position is on a line past the end of the buffer |
| `lsp-label-offsets->text` | `(lsp-label-offsets->text label offsets)`{.sig} The slice of `label` that a `ParameterInformation`-style `(start end)` offset pair from a server's answer names |

Servers count columns in different units, so a position in a server's answer means something only to the server that sent it. HUME keeps track of which server sent each position:

- To send a position, take it from `lsp-position-params`, `tracked-position-params`, `lsp-primary-range-params` or `lsp-linewise-ranges-params`. Each server receives it in its own units. Add your own keys to the params hashmap with `hashmap-set`, but don't build positions yourself.
- The `"uri"` in these params is its own kind of value, not a string: each server receives the URI it opened the buffer under. A buffer with no file has params too. No server takes a request for it, so the request gets an `'unavailable` error.
- To use a position from an answer, convert it with `lsp-position->char-offset`, `lsp-range->char-range`, `lsp-label-offsets->text` or `lsp-location`. They take positions from a server's answer only: `lsp-position->char-offset`, `lsp-range->char-range` and `lsp-location` raise for anything else, such as a range you built yourself.

## Locations

| Call | Effect |
|------|--------|
| `lsp-location` | `(lsp-location uri range)`{.sig} A `Location` made of the `uri` string and a `range` from a server's answer (a `DocumentSymbol`'s `selectionRange`, say), for `goto-location!` and `lsp-locations->places` |
| `lsp-locations->places` | `(lsp-locations->places locs)`{.sig} One place hashmap per `Location`/`LocationLink` in `locs`, in order, or `#f` for one HUME cannot jump to. See [Locations](#locations) |
| `lsp-locations->merged-places` | `(lsp-locations->merged-places locs)`{.sig} A hashmap of `'places`, the places without the `#f` entries and without repeats, and `'skipped`, how many `#f` entries there were. See [Locations](#locations) |

Each `lsp-locations->places` entry is a hashmap of `'path`, `'line`, `'grapheme-col-or-wire`, `'buffer` and `'location`:

- `'buffer` is the open buffer the location is in, or `#f` when the file is not open.
- `'location` is the location itself, for `goto-location!`.
- When the file is open, the column is a grapheme column, counted in characters as you see them. Otherwise it is the column the server sent, in its own units.

An entry is `#f` for a location HUME cannot jump to: a URI that is not a `file://` URI, or a line past the end of the file's open buffer.

Two servers naming one place give two entries. `lsp-locations->merged-places` keeps only the first entry for each path, line and column, leaves out the `#f` entries and counts them in `'skipped`. Use it for places to show or jump to when several servers answered.

## Workspace edits

| Call | Effect |
|------|--------|
| `apply-workspace-edit!` | `(apply-workspace-edit! buffer wsedit [#:expect-generation gen])`{.sig} Apply an LSP `WorkspaceEdit` to every buffer it touches, and return how many buffers changed. See [Workspace edits](#workspace-edits) |

`apply-workspace-edit!` takes a JSON handle onto a `WorkspaceEdit`, such as an `lsp-request!` response. The edit for `buffer` is made as `apply-text-edits!` makes it. Every other buffer is edited without a pane, as [Text edits](plugin-api/editing.md#text-edits) describes. A file with no edits is left alone, not opened.

The number of buffers changed also shows on the statusline unless none changed. `#:expect-generation` works as for [`apply-text-edits!`](plugin-api/editing.md#editing-navigation).

## Attachment triggers

| Call | Effect |
|------|--------|
| `set-attachment-hook-triggers!` | `(set-attachment-hook-triggers! buffer source server feature chars)`{.sig} Set the characters, a list of chars, that fire the `on-trigger-char` hook, tagged `source`, when typed in `buffer` while `server` handles `feature`, a symbol such as `'signature-help`, for it. The one-buffer form of [`set-hook-triggers!`](plugin-api/completion.md). See [Attachment triggers](#attachment-triggers) |
| `set-attachment-completion-triggers!` | `(set-attachment-completion-triggers! buffer source server feature chars)`{.sig} The same for the characters that invoke `'buffer` completion source `source`: the one-buffer form of [`set-completion-triggers!`](plugin-api/completion.md) |

`set-attachment-hook-triggers!` and `set-attachment-completion-triggers!` take `server` as `on-lsp-attach` passes it. Nothing is set unless the language's server list lets `server` handle `feature` for the buffer and `server` supports it, so `on-lsp-attach` can call them for every server. They do nothing when the buffer is not attached to `server`.

The triggers are removed when the buffer detaches from `server`, and when a change to the language's server list alters what `server` handles for the buffer. In the second case `on-lsp-attach` fires again, so register there.

## JSON handles

An `lsp-request!` response, `lsp-capabilities`, a `buffer-diagnostics` entry's `'raw` field, the `on-lsp-notification` hook's params, `on-completion-accept`'s item and `json-parse`'s result are opaque JSON handles, not decoded hashmaps. Read them with these calls instead of `hashmap-ref`/`hashmap?`/`list?`:

| Call | Effect |
|------|--------|
| `json-parse` | `(json-parse str)`{.sig} Decode a JSON string: an object or array becomes a JSON handle, a scalar a Scheme value, and `null` the symbol `null` |
| `json-ref` | `(json-ref j seg ...)`{.sig} Look up a path of string keys and integer indices inside handle `j`. A nested object or array comes back as another handle, a scalar as a Scheme string, number or boolean, and `null` as the symbol `null`. Raises, naming the full path, on a missing key, an out-of-range index, or indexing into the wrong kind of container |
| `json-ref-or` | `(json-ref-or j default seg ...)`{.sig} `json-ref`, but `default` in place of raising when the path doesn't resolve or the value there is `null` |
| `json-contains?` | `(json-contains? j seg ...)`{.sig} `#t` if the path resolves; a `null` value at the end still counts as present |
| `json-list` | `(json-list j)`{.sig} The elements of `j`, a JSON array handle, as a list, each converted as `json-ref` would. Raises if `j` isn't an array |
| `json-array?`<br>`json-object?` | `(json-array? v)`{.sig} `(json-object? v)`{.sig} `#t` if `v` is a JSON handle onto an array/object, `#f` for anything else, including a value that isn't a handle |

Values HUME builds itself, rather than decoding from a server's JSON, are ordinary hashmaps read with `hashmap-ref`: `lsp-request!`'s `err`, `lsp-server-status`, and a `buffer-diagnostics` entry outside its `'raw` field.
