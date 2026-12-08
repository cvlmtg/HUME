//! The libraries of natives HUME defines on a [`SchemeHost`](super::SchemeHost).

use hume_scheme::{Error, Interpreter, LibraryNamePart, Native};

use super::ScriptEmbedding;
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
fn raise(message: String) -> Error {
    Error::new(message, Vec::new())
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
