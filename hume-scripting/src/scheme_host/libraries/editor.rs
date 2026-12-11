//! `(hume editor)`: every call a script makes on the editor, over the natives
//! of `(hume %editor)`.
//!
//! `(hume %editor)` holds every procedure that is a native, public or
//! private. `(hume editor)` is a source library that re-exports the public
//! ones and defines what is Scheme: the declarations are in `editor.scm`,
//! whose own `export` names what it defines. The re-exports are built from
//! the native tables, so the two cannot name different procedures. A private
//! native is one the source library's Scheme calls and the library does not
//! export.
//!
//! A native runs no Scheme code, so a procedure that calls one back is
//! written in Scheme. `editor.scm` holds `hash` and the procedures that call
//! back into the script or keep state across calls:
//!
//! - `hash` builds a hashmap with the default comparator from keys and
//!   values in turn: the shape of the structured values the editor's
//!   procedures take and hand back.
//! - `debounce` and `debounce-by` wrap a procedure so that calls inside `ms`
//!   milliseconds run it once, with the last call's arguments, one pending
//!   timer per key for `debounce-by`.
//! - `call!` runs the command `name`. A command a script defined runs in the
//!   frame of the code that defined it, bracketed by its inline-output
//!   state, and leaves the frame after it returns and after it raises. A
//!   name that only a plugin's lazy entry owns activates the entry first,
//!   and raises when the entry loaded without defining the command and when
//!   it failed to load. Any other name is a native command, which runs
//!   through the editor on the pane `call!` is given, and a paste it parked
//!   is finished once it returns.
//! - `paste-text!` pastes text into the focused pane, then finishes the
//!   paste. Finishing activates the plugin entries declared on the paste's
//!   event, asks each `on-paste` handler in registration order about each
//!   selection (a handler is given the text the one before it answered), and
//!   lands the paste with the answers. A handler runs read-only in the frame
//!   of the code that registered it; one that raises, writes or answers
//!   anything but text or `#f` is reported and counts as `#f`.
//! - `live-picker!` opens a picker whose query drives `#:source`, a procedure
//!   of the picker's token and the query. A query change stops the source
//!   that is running and calls it again after `#:debounce-ms`; a source that
//!   raises leaves the picker with no rows and raises. A non-empty `#:query`
//!   calls the source at once.
//! - `picker-command-source` makes such a source from `argv-for`, a procedure
//!   of the query that answers the argv of a program to spawn as the
//!   picker's source, or `#f` for no rows.
//! - `load-plugin!` loads a plugin: its manifest, or its main entry when it
//!   has no manifest. Each entry loads, with `load`, into the environment
//!   `%environment` makes for its plugin, so a plugin's definitions
//!   are in no other plugin's environment and not in the caller's. A file
//!   the plugin's code loads joins that environment too, since an
//!   interaction environment's own `load` loads into it. An entry
//!   that raises is contained: its failure is recorded for the run to
//!   report, with the place of the error in the plugin's code, and the run
//!   goes on.
//!
//! It also holds what only the host calls, handed over with
//! `%host-procedures!` when the library loads: the activation of a plugin
//! entry, the finish of a paste, the call of a held event's handler with its
//! `done`, the loading of a runtime script into the environment HUME's own
//! scripts share, and the reader of a language's bundled data file.
//! `%bundled-language-config` reads `scheme/languages/<name>.scm` of the
//! runtime directory with `read-data-file`. It answers the pair of the
//! file's path and the datum read, which `syntax::bundled_language_fields`
//! checks, or `#f` when there is no runtime directory or no file, and
//! raises an error that names the file for one that does not read.
//!
//! Each group of procedures is a module of its own with a `NATIVES` table of
//! the natives `(hume editor)` exports and, where the group has them, a
//! `PRIVATE` table. The row of the library in
//! [`LIBRARIES`](super::LIBRARIES) lists every table once.

pub(super) mod buffers;
pub(super) mod commands;
pub(super) mod completion;
pub(in crate::scheme_host) mod decorations;
pub(super) mod edits;
pub(super) mod hooks;
pub(super) mod host;
pub(super) mod keys;
pub(super) mod lsp;
pub(super) mod messages;
pub(super) mod plugins;
pub(super) mod registers;
pub(super) mod settings;
pub(in crate::scheme_host) mod syntax;
pub(super) mod timers;
pub(super) mod ui;

/// The name of the library of natives.
pub(super) const NAME: &[&str] = &["hume", "%editor"];

/// The name of the source library `(hume editor)`.
pub(super) const SOURCE_NAME: &[&str] = &["hume", "editor"];
