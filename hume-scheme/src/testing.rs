//! Helpers the crate's test modules share.

mod assertions;
mod compile;
mod evaluate;
mod growth;
mod host;
mod srfi_names;
mod temp_file;
mod values;

pub(crate) use assertions::*;
pub(crate) use compile::*;
pub(crate) use evaluate::*;
pub(crate) use growth::*;
pub(crate) use host::*;
pub(crate) use srfi_names::*;
pub(crate) use temp_file::*;
pub(crate) use values::*;

/// The source name the tests evaluate and compile under.
pub(crate) const SOURCE_NAME: &str = "test";
