//! `(hume editor)`: every call a script makes on the editor, over the natives
//! of `(hume %editor)`.
//!
//! `(hume %editor)` holds every procedure that is a native, public or
//! private. `(hume editor)` is a source library that re-exports the public
//! ones and defines what is Scheme: the declarations are in `editor.scm`, and
//! the export list is built from the native tables and the row's
//! `scheme_exports`, so the two cannot name different procedures. A private
//! native is one the source library's Scheme calls and the library does not
//! export.
//!
//! Each group of procedures is a module of its own with a `NATIVES` table of
//! the natives `(hume editor)` exports and, where the group has them, a
//! `PRIVATE` table. The row of the library in
//! [`LIBRARIES`](super::LIBRARIES) lists every table once.

pub(super) mod messages;

/// The name of the library of natives.
pub(super) const NAME: &[&str] = &["hume", "%editor"];

/// The name of the source library `(hume editor)`.
pub(super) const SOURCE_NAME: &[&str] = &["hume", "editor"];
