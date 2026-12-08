//! The libraries of natives HUME defines on a [`SchemeHost`](super::SchemeHost).

use std::path::Path;

use hume_scheme::{Error, Heap, Interpreter, LibraryNamePart, Native, Value};

use super::{ScriptEmbedding, convert};
use crate::ScriptValue;
use crate::procedures::fs::FsError;

pub(super) mod fs;
pub(super) mod platform;
pub(super) mod process;
pub(super) mod text;

/// Each library: its name and its natives.
const LIBRARIES: &[(&[&str], &[Native<ScriptEmbedding>])] = &[
    (fs::NAME, fs::NATIVES),
    (platform::NAME, platform::NATIVES),
    (process::NAME, process::NATIVES),
    (text::NAME, text::NATIVES),
];

/// An error with `message` and no irritants.
pub(super) fn raise(message: String) -> Error {
    Error::new(message, Vec::new())
}

/// A list of `strings`.
fn string_list(heap: &mut Heap, strings: Vec<String>) -> Value {
    convert::script_value(
        heap,
        ScriptValue::List(strings.into_iter().map(ScriptValue::String).collect()),
    )
}

/// `text`, or `#f` for none.
fn string_or_absent(heap: &mut Heap, text: Option<String>) -> Value {
    convert::script_value(heap, text.map_or(ScriptValue::ABSENT, ScriptValue::String))
}

/// The text of `path`, or `#f` for none.
fn text_or_absent(heap: &mut Heap, path: Option<&Path>) -> Value {
    string_or_absent(heap, path.map(|path| path.to_string_lossy().into_owned()))
}

/// The error a refused filesystem function raises: a failed filesystem
/// operation is a file error.
fn raise_fs(error: FsError) -> Error {
    match error {
        FsError::File(message) => Error::file(message, Vec::new()),
        FsError::Other(message) => raise(message),
    }
}

/// Defines every library of natives in `interpreter`.
pub(super) fn define(interpreter: &mut Interpreter<ScriptEmbedding>) {
    for &(name, natives) in LIBRARIES {
        let name: Vec<LibraryNamePart> = name
            .iter()
            .map(|part| LibraryNamePart::Identifier((*part).into()))
            .collect();
        interpreter.define_library(&name, natives);
    }
}
